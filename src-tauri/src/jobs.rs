use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore, watch};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobStatusEvent {
    pub job_id: String,
    pub state: JobState,
    pub stage: String,
    pub progress_percent: f32,
    pub message: String,
}

struct JobEntry {
    state: JobState,
    cancel_tx: watch::Sender<bool>,
}

/// Manages concurrent async jobs by UUID, supports immediate cancellation,
/// and enforces strictly sequential execution of heavy GPU/Vulkan/AMF stages.
#[derive(Clone)]
pub struct JobManager {
    jobs: Arc<Mutex<HashMap<Uuid, JobEntry>>>,
    /// Single-permit semaphore ensuring heavy GPU stages (`whisper-cli`, `llama-server`,
    /// `ffmpeg` AMF) never compete for VRAM, PCIe bandwidth, or driver queues.
    gpu_semaphore: Arc<Semaphore>,
}

impl Default for JobManager {
    fn default() -> Self {
        Self::new()
    }
}

impl JobManager {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(Mutex::new(HashMap::new())),
            gpu_semaphore: Arc::new(Semaphore::new(1)),
        }
    }

    /// Registers a new job and returns its `(Uuid, cancel_receiver)`.
    pub async fn create_job(&self) -> (Uuid, watch::Receiver<bool>) {
        let id = Uuid::new_v4();
        let (tx, rx) = watch::channel(false);
        let mut guard = self.jobs.lock().await;
        guard.insert(
            id,
            JobEntry {
                state: JobState::Queued,
                cancel_tx: tx,
            },
        );
        (id, rx)
    }

    /// Acquires the exclusive sequential GPU/heavy-stage permit.
    pub async fn acquire_gpu_slot(&self) -> tokio::sync::OwnedSemaphorePermit {
        self.gpu_semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("GPU semaphore should never be closed")
    }

    pub async fn set_state(&self, id: Uuid, state: JobState) {
        let mut guard = self.jobs.lock().await;
        if let Some(entry) = guard.get_mut(&id) {
            entry.state = state;
        }
    }

    pub async fn get_state(&self, id: Uuid) -> Option<JobState> {
        let guard = self.jobs.lock().await;
        guard.get(&id).map(|e| e.state)
    }

    /// Signals cancellation to a running or queued job. Returns `true` if the job existed.
    pub async fn cancel_job(&self, id: Uuid) -> bool {
        let mut guard = self.jobs.lock().await;
        if let Some(entry) = guard.get_mut(&id) {
            entry.state = JobState::Cancelled;
            let _ = entry.cancel_tx.send(true);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn registers_updates_and_cancels_jobs() {
        let mgr = JobManager::new();
        let (id, rx) = mgr.create_job().await;

        assert_eq!(mgr.get_state(id).await, Some(JobState::Queued));
        assert!(!*rx.borrow());

        mgr.set_state(id, JobState::Running).await;
        assert_eq!(mgr.get_state(id).await, Some(JobState::Running));

        assert!(mgr.cancel_job(id).await);
        assert_eq!(mgr.get_state(id).await, Some(JobState::Cancelled));
        assert!(*rx.borrow());

        assert!(!mgr.cancel_job(Uuid::new_v4()).await);
    }

    #[tokio::test]
    async fn gpu_semaphore_enforces_sequential_execution() {
        let mgr = JobManager::new();
        let permit = mgr.acquire_gpu_slot().await;
        assert!(mgr.gpu_semaphore.try_acquire().is_err());
        drop(permit);
        assert!(mgr.gpu_semaphore.try_acquire().is_ok());
    }
}
