//! Thread-safe background render job registry for non-blocking MCP rendering.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RenderJobStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

impl RenderJobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "QUEUED",
            Self::Running => "RUNNING",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderJob {
    pub job_id: String,
    pub seq: u64,
    pub status: RenderJobStatus,
    pub progress: u8,
    pub message: String,
    pub output_path: Option<String>,
    pub error: Option<String>,
    pub video_path: String,
    pub video_duration: f64,
    pub created_at: Instant,
}

/// Thread-safe registry tracking active and finished background render jobs.
#[derive(Debug, Clone, Default)]
pub struct RenderJobRegistry {
    jobs: Arc<Mutex<HashMap<String, RenderJob>>>,
    next_seq: Arc<AtomicU64>,
}

impl RenderJobRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_job(&self, video_path: String, video_duration: f64) -> String {
        let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let job_id = format!("render_{short_id}");
        let seq = self.next_seq.fetch_add(1, Ordering::SeqCst);

        let job = RenderJob {
            job_id: job_id.clone(),
            seq,
            status: RenderJobStatus::Queued,
            progress: 0,
            message: "Initializing background video rendering...".to_string(),
            output_path: None,
            error: None,
            video_path,
            video_duration: (video_duration * 100.0).round() / 100.0,
            created_at: Instant::now(),
        };

        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(job_id.clone(), job);
        job_id
    }

    pub fn mark_running(&self, job_id: &str, message: impl Into<String>) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = guard.get_mut(job_id) {
            job.status = RenderJobStatus::Running;
            job.message = message.into();
        }
    }

    pub fn update_progress(&self, job_id: &str, pct_0_to_1: f64, message: Option<&str>) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = guard.get_mut(job_id) {
            if pct_0_to_1.is_finite() {
                let pct = (pct_0_to_1 * 100.0).round().clamp(0.0, 100.0) as u8;
                job.progress = pct;
            }
            if let Some(msg) = message {
                if !msg.trim().is_empty() {
                    job.message = msg.to_string();
                }
            }
        }
    }

    pub fn mark_completed(&self, job_id: &str, output_path: String) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = guard.get_mut(job_id) {
            job.status = RenderJobStatus::Completed;
            job.progress = 100;
            job.message = "Rendering completed successfully.".to_string();
            job.output_path = Some(output_path);
        }
    }

    pub fn mark_failed(&self, job_id: &str, err_msg: String) {
        let mut guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = guard.get_mut(job_id) {
            job.status = RenderJobStatus::Failed;
            job.message = format!("Render failed: {err_msg}");
            job.error = Some(err_msg);
        }
    }

    pub fn get_job(&self, job_id: &str) -> Option<RenderJob> {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(job_id).cloned()
    }

    /// Formats `get_render_status` JSON response matching `mcp_server.py`.
    pub fn get_status_json(&self, job_id: Option<&str>) -> Value {
        let guard = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return json!({
                "status": "NOT_FOUND",
                "message": "No background render jobs found."
            });
        }

        let job_opt = match job_id.map(str::trim).filter(|s| !s.is_empty()) {
            None => guard.values().max_by_key(|j| j.seq),
            Some(id) => match guard.get(id) {
                Some(j) => Some(j),
                None => {
                    return json!({
                        "status": "NOT_FOUND",
                        "job_id": id,
                        "message": format!("Job ID '{id}' not found.")
                    });
                }
            },
        };

        let Some(job) = job_opt else {
            return json!({
                "status": "NOT_FOUND",
                "message": "No background render jobs found."
            });
        };

        let elapsed = (job.created_at.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        let mut res = json!({
            "job_id": job.job_id,
            "status": job.status.as_str(),
            "progress": job.progress,
            "message": job.message,
            "output_path": job.output_path,
            "elapsed_seconds": elapsed
        });

        if let Some(ref err) = job.error {
            if let Some(obj) = res.as_object_mut() {
                obj.insert("error".to_string(), Value::String(err.clone()));
            }
        }
        res
    }
}
