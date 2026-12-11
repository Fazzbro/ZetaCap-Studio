//! Background worker threads (`std::thread` + `std::sync::mpsc`) for non-blocking GUI execution.

use crate::services::{
    analyze_face_tracking, check_silences, compile_prep_videos, render_final_video,
    render_style_preview, transcribe_video, PreviewRenderOutput,
};
use crate::state::WorkerKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use zetacap_core::{AppConfig, AudioSegment, RenderSettings, WordOverride, WordTimestamp, ZoomKeyframe};

/// Events emitted by background worker threads back to the `eframe` UI thread.
#[derive(Debug)]
pub enum WorkerEvent {
    Progress {
        kind: WorkerKind,
        fraction: f32,
        message: String,
    },
    TranscriptionDone(Result<Vec<WordTimestamp>, String>),
    FaceTrackingDone(Result<Vec<ZoomKeyframe>, String>),
    SilenceCheckDone(Result<(bool, Vec<AudioSegment>), String>),
    StylePreviewDone {
        generation: u64,
        result: Result<PreviewRenderOutput, String>,
    },
    RenderDone(Result<PathBuf, String>),
    CompileDone(Result<PathBuf, String>),
}

/// Coordinates background worker threads and cancellation flags.
pub struct WorkerManager {
    tx: Sender<WorkerEvent>,
    rx: Receiver<WorkerEvent>,
    active_cancel: Option<Arc<AtomicBool>>,
    preview_generation: u64,
}

impl Default for WorkerManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkerManager {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            active_cancel: None,
            preview_generation: 0,
        }
    }

    pub fn current_preview_generation(&self) -> u64 {
        self.preview_generation
    }

    pub fn request_cancel(&self) {
        if let Some(ref flag) = self.active_cancel {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn clear_cancel_handle(&mut self) {
        self.active_cancel = None;
    }

    pub fn poll(&self) -> Vec<WorkerEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            events.push(ev);
        }
        events
    }

    pub fn spawn_style_preview(
        &mut self,
        settings: RenderSettings,
        words: Vec<WordTimestamp>,
        overrides: Vec<WordOverride>,
        timestamp_sec: f64,
        show_raw_video: bool,
        app_config: AppConfig,
    ) -> u64 {
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let gen = self.preview_generation;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = render_style_preview(
                &settings,
                &words,
                &overrides,
                timestamp_sec,
                show_raw_video,
                &app_config,
            );
            let _ = tx.send(WorkerEvent::StylePreviewDone {
                generation: gen,
                result,
            });
        });
        gen
    }

    pub fn spawn_transcription(
        &mut self,
        video_path: PathBuf,
        model_size: String,
        app_config: AppConfig,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let tx_done = self.tx.clone();
        let tx_prog = std::sync::Mutex::new(self.tx.clone());
        std::thread::spawn(move || {
            let on_prog = move |fraction: f32, msg: &str| {
                if let Ok(g) = tx_prog.lock() {
                    let _ = g.send(WorkerEvent::Progress {
                        kind: WorkerKind::Transcription,
                        fraction,
                        message: msg.to_string(),
                    });
                }
            };
            let res = transcribe_video(&video_path, &model_size, &app_config, &on_prog, &cancel);
            let _ = tx_done.send(WorkerEvent::TranscriptionDone(res));
        });
    }

    pub fn spawn_face_tracking(
        &mut self,
        video_path: PathBuf,
        settings: RenderSettings,
        app_config: AppConfig,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let tx_done = self.tx.clone();
        let tx_prog = std::sync::Mutex::new(self.tx.clone());
        std::thread::spawn(move || {
            let on_prog = move |fraction: f32, msg: &str| {
                if let Ok(g) = tx_prog.lock() {
                    let _ = g.send(WorkerEvent::Progress {
                        kind: WorkerKind::FaceTracking,
                        fraction,
                        message: msg.to_string(),
                    });
                }
            };
            let res = analyze_face_tracking(&video_path, &settings, &app_config, &on_prog, &cancel);
            let _ = tx_done.send(WorkerEvent::FaceTrackingDone(res));
        });
    }

    pub fn spawn_silence_check(
        &mut self,
        video_path: PathBuf,
        podcast_mode: bool,
        aggression_db: i32,
        is_prep_autocut: bool,
        app_config: AppConfig,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(WorkerEvent::Progress {
                kind: WorkerKind::SilenceCheck,
                fraction: 0.2,
                message: "Analyzing audio silences with FFmpeg...".to_string(),
            });
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(WorkerEvent::SilenceCheckDone(Err(
                    "Silence check cancelled.".to_string(),
                )));
                return;
            }
            let res = check_silences(&video_path, podcast_mode, aggression_db, &app_config)
                .map(|segs| (is_prep_autocut, segs));
            let _ = tx.send(WorkerEvent::SilenceCheckDone(res));
        });
    }

    pub fn spawn_render(
        &mut self,
        settings: RenderSettings,
        words: Vec<WordTimestamp>,
        overrides: Vec<WordOverride>,
        app_config: AppConfig,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let tx_done = self.tx.clone();
        let tx_prog = std::sync::Mutex::new(self.tx.clone());
        std::thread::spawn(move || {
            let on_prog = move |fraction: f32, msg: &str| {
                if let Ok(g) = tx_prog.lock() {
                    let _ = g.send(WorkerEvent::Progress {
                        kind: WorkerKind::VideoRender,
                        fraction,
                        message: msg.to_string(),
                    });
                }
            };
            let res = render_final_video(&settings, &words, &overrides, &app_config, &on_prog, &cancel);
            let _ = tx_done.send(WorkerEvent::RenderDone(res));
        });
    }

    pub fn spawn_prep_compile(
        &mut self,
        clips: Vec<(PathBuf, f64, f64)>,
        music_path: Option<PathBuf>,
        music_volume: f32,
        app_config: AppConfig,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        let tx_done = self.tx.clone();
        let tx_prog = std::sync::Mutex::new(self.tx.clone());
        std::thread::spawn(move || {
            let on_prog = move |fraction: f32, msg: &str| {
                if let Ok(g) = tx_prog.lock() {
                    let _ = g.send(WorkerEvent::Progress {
                        kind: WorkerKind::PrepCompile,
                        fraction,
                        message: msg.to_string(),
                    });
                }
            };
            let res = compile_prep_videos(
                &clips,
                music_path.as_deref(),
                music_volume,
                &app_config,
                &on_prog,
                &cancel,
            );
            let _ = tx_done.send(WorkerEvent::CompileDone(res));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn worker_manager_style_preview_and_silence_cancel() {
        let mut mgr = WorkerManager::new();
        let cfg = AppConfig::default();
        let settings = RenderSettings::default();

        let gen1 = mgr.spawn_style_preview(settings.clone(), vec![], vec![], 0.0, false, cfg.clone());
        let gen2 = mgr.spawn_style_preview(settings, vec![], vec![], 0.0, false, cfg.clone());
        assert!(gen2 > gen1);
        assert_eq!(mgr.current_preview_generation(), gen2);

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut saw_latest = false;
        while Instant::now() < deadline {
            for ev in mgr.poll() {
                if let WorkerEvent::StylePreviewDone { generation, result } = ev {
                    if generation == gen2 {
                        let out = result.expect("preview should render");
                        assert_eq!(out.rgba.dimensions(), (1080, 1920));
                        saw_latest = true;
                    }
                }
            }
            if saw_latest {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(saw_latest, "timed out waiting for background style preview");

        // Cancel test for silence check on missing file
        mgr.spawn_silence_check(
            PathBuf::from("nonexistent_video.mp4"),
            false,
            -35,
            false,
            cfg,
        );
        mgr.request_cancel();
        let cancel_deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_silence = false;
        while Instant::now() < cancel_deadline {
            for ev in mgr.poll() {
                if let WorkerEvent::SilenceCheckDone(res) = ev {
                    assert!(res.is_err());
                    saw_silence = true;
                }
            }
            if saw_silence {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_silence);
    }
}
