import React, { useEffect, useMemo, useRef, useState } from 'react';
import { RefreshCw, Upload, Eye, Sparkles, Play, Pause } from 'lucide-react';
import heroMonitorImg from '../assets/hero-studio-monitor.jpg';
import { toAssetUrl } from '../lib/tauri';
import { MotionOverlayRenderer } from '../motion/MotionOverlayRenderer';
import { formatTimecode, type MotionCue } from '../types/studio';

interface CinemaStageCardProps {
  previewDataUrl: string;
  previewSize: [number, number] | null;
  captionSummary: string;
  previewInFlight: boolean;
  showRawVideo: boolean;
  onToggleRaw: () => void;
  timestampSec: number;
  durationSec: number;
  onTimestampChange: (val: number) => void;
  onRefreshPreview: () => void;
  inputVideoPath: string | null;
  onPickVideo: () => void;
  onTranscribeVideo: () => void;
  aspectRatio: string;
  motionCues: MotionCue[];
}

type Orientation = 'portrait' | 'landscape' | 'square';

function resolveOrientation(
  previewSize: [number, number] | null,
  aspectRatio: string,
): Orientation {
  if (previewSize && previewSize[0] > 0 && previewSize[1] > 0) {
    const [w, h] = previewSize;
    if (w > h * 1.05) return 'landscape';
    if (h > w * 1.05) return 'portrait';
    return 'square';
  }
  const lower = aspectRatio.toLowerCase();
  if (lower.includes('16:9') || lower.includes('landscape')) return 'landscape';
  if (lower.includes('1:1') || lower.includes('square')) return 'square';
  return 'portrait';
}

export const CinemaStageCard: React.FC<CinemaStageCardProps> = ({
  previewDataUrl,
  previewSize,
  captionSummary,
  previewInFlight,
  showRawVideo,
  onToggleRaw,
  timestampSec,
  durationSec,
  onTimestampChange,
  onRefreshPreview,
  inputVideoPath,
  onPickVideo,
  onTranscribeVideo,
  aspectRatio,
  motionCues,
}) => {
  const filename = inputVideoPath
    ? inputVideoPath.split(/[\\/]/).pop() ?? inputVideoPath
    : null;

  const orientation = useMemo(
    () => resolveOrientation(previewSize, aspectRatio),
    [previewSize, aspectRatio],
  );

  const isIdle = !inputVideoPath && !previewDataUrl && motionCues.length === 0;

  const frameBoxClass =
    orientation === 'landscape'
      ? 'aspect-video w-full max-w-[820px] max-h-[465px]'
      : orientation === 'square'
        ? 'aspect-square h-[450px] w-auto max-w-full'
        : 'aspect-[9/16] h-[520px] w-auto max-w-full';

  const orientationLabel =
    orientation === 'landscape'
      ? '16:9 LANDSCAPE'
      : orientation === 'square'
        ? '1:1 SQUARE'
        : '9:16 PORTRAIT';

  // Logical export canvas dimensions used for scaling MotionOverlayRenderer accurately
  const logicalW = orientation === 'landscape' ? 1920 : 1080;
  const logicalH = orientation === 'portrait' ? 1920 : 1080;

  // 60fps Motion Preview Playback State
  const [isPlayingMotion, setIsPlayingMotion] = useState(false);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const frameRef = useRef<HTMLDivElement | null>(null);
  const [boxScale, setBoxScale] = useState(0.28);

  const firstVideoPath = useMemo(
    () => inputVideoPath?.split(';')[0]?.trim() || '',
    [inputVideoPath],
  );
  const videoSrc = useMemo(() => toAssetUrl(firstVideoPath), [firstVideoPath]);

  // Measure preview box width to scale 1080/1920px motion graphics cleanly
  useEffect(() => {
    const el = frameRef.current;
    if (!el) return;
    const update = () => {
      const w = el.clientWidth;
      if (w > 0) setBoxScale(w / logicalW);
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, [logicalW, isIdle, orientation]);

  // Drive 60fps motion playback clock (uses <video> when loaded, else RAF clock)
  useEffect(() => {
    if (!isPlayingMotion) {
      if (videoRef.current && !videoRef.current.paused) {
        videoRef.current.pause();
      }
      return;
    }
    if (videoRef.current && videoSrc) {
      videoRef.current.currentTime = timestampSec;
      videoRef.current.play().catch(() => {});
      return;
    }
    let rafId = 0;
    let last = performance.now();
    const maxD = Math.max(1, durationSec);
    const tick = (now: number) => {
      const dt = (now - last) / 1000;
      last = now;
      onTimestampChange(timestampSec + dt >= maxD ? 0 : timestampSec + dt);
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [isPlayingMotion, videoSrc, durationSec]);

  const activeMotionCues = useMemo(
    () =>
      motionCues.filter(
        (c) => timestampSec >= c.start_sec && timestampSec <= c.start_sec + c.duration_sec,
      ),
    [motionCues, timestampSec],
  );

  return (
    <section className="w-full">
      {/* Editorial Restrained Hero Line (Werk Proportions) */}
      <div className="flex flex-col md:flex-row md:items-end justify-between gap-4 mb-5">
        <div>
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.08em] text-[#787670]">
            01 · VISUAL MONITORING STAGE
          </span>
          <h1 className="text-[28px] md:text-[32px] font-medium leading-[1.12] tracking-[-0.03em] text-[#141413] mt-1">
            Nothing between your voice
            <br />
            and kinetic frame precision.
          </h1>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={onPickVideo}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[12px] font-medium text-[#141413] hover:bg-[#F2EFE9] transition-colors cursor-pointer"
          >
            <Upload className="w-3.5 h-3.5 text-[#787670]" />
            <span>{filename ? 'Switch Video' : 'Load Video Clip'}</span>
          </button>
          <button
            type="button"
            onClick={onTranscribeVideo}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[#E5DFC5] text-[#181816] text-[12px] font-medium hover:bg-[#DBD3B2] transition-colors cursor-pointer"
          >
            <Sparkles className="w-3.5 h-3.5" />
            <span>Transcribe AI</span>
          </button>
        </div>
      </div>

      {/* Main Studio Display Container */}
      <div className="rounded-[20px] border border-[#E5E4DF] bg-[#FFFFFF] overflow-hidden shadow-[0_12px_32px_-8px_rgba(20,20,19,0.05)]">
        {isIdle ? (
          <div className="relative w-full h-[430px] bg-[#0F0F0E] flex items-center justify-center overflow-hidden">
            <img
              src={heroMonitorImg}
              alt="Anodized studio monitor on warm oak desk"
              className="absolute inset-0 w-full h-full object-cover"
            />
            <div className="relative z-10 w-full max-w-[270px] rounded-[12px] bg-[#FFFFFF]/95 backdrop-blur-md border border-[#141413]/[0.08] p-4 shadow-[0_18px_38px_rgba(20,20,19,0.16)]">
              <div className="flex items-center justify-between mb-2">
                <span className="font-mono-tech text-[9.5px] uppercase tracking-[0.06em] text-[#787670]">
                  READY FOR MEDIA
                </span>
                <span className="w-1.5 h-1.5 rounded-full bg-[#141413]" />
              </div>
              <p className="text-[12.5px] font-medium text-[#141413] leading-[1.35]">
                Drop or select a vertical reel, talking-head, or audio track.
              </p>
              <p className="text-[11px] text-[#787670] mt-1">
                Target canvas: {aspectRatio}
              </p>
              <div className="flex items-center gap-2 mt-3.5">
                <button
                  type="button"
                  onClick={onPickVideo}
                  className="px-3 py-1 rounded-full bg-[#E5DFC5] text-[#181816] text-[11px] font-medium hover:bg-[#DCD4B4] transition-colors cursor-pointer"
                >
                  + Select Video
                </button>
                <button
                  type="button"
                  onClick={onRefreshPreview}
                  className="px-3 py-1 rounded-full bg-[#F2EFE9] text-[#141413] text-[11px] font-medium hover:bg-[#E5E4DF] transition-colors cursor-pointer"
                >
                  Render Sample
                </button>
              </div>
            </div>
          </div>
        ) : (
          <div className="relative w-full py-6 px-4 md:px-8 bg-[#F2EFE9]/70 flex flex-col items-center justify-center overflow-hidden">
            {/* Top Hardware Telemetry Bar */}
            <div className="w-full flex flex-wrap items-center justify-between gap-2 mb-3.5">
              <div className="flex items-center gap-2 min-w-0">
                {filename && (
                  <span className="font-mono-tech text-[10px] px-2.5 py-1 rounded-full bg-[#FFFFFF] text-[#141413] border border-[#E5E4DF] max-w-[240px] truncate">
                    {filename}
                  </span>
                )}
                {captionSummary && (
                  <span className="text-[11px] px-2.5 py-1 rounded-full bg-[#141413] text-[#E5DFC5] max-w-[280px] truncate">
                    “{captionSummary}”
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2">
                <span className="font-mono-tech text-[10px] px-2.5 py-1 rounded-full bg-[#FFFFFF] text-[#141413] border border-[#E5E4DF]">
                  {orientationLabel}
                </span>
                {previewSize && (
                  <span className="font-mono-tech text-[10px] px-2.5 py-1 rounded-full bg-[#FFFFFF] text-[#787670] border border-[#E5E4DF]">
                    {previewSize[0]}×{previewSize[1]}
                  </span>
                )}
                {activeMotionCues.length > 0 && (
                  <span className="font-mono-tech text-[10px] px-2.5 py-1 rounded-full bg-[#E5DFC5] text-[#181816]">
                    {activeMotionCues.length} MOTION FX
                  </span>
                )}
                {previewInFlight && !isPlayingMotion && (
                  <span className="font-mono-tech text-[10px] px-2.5 py-1 rounded-full bg-[#E5DFC5] text-[#181816]">
                    UPDATING
                  </span>
                )}
              </div>
            </div>

            {/* Dynamic Portrait / Landscape / Square Hardware Frame */}
            <div
              ref={frameRef}
              className={`${frameBoxClass} relative bg-[#0F0F0E] rounded-[14px] border border-[#141413]/20 shadow-[0_18px_40px_rgba(20,20,19,0.18)] flex items-center justify-center overflow-hidden transition-all duration-200`}
            >
              {/* Underlying Live Video when playing, or Rust VFX PNG when paused */}
              {videoSrc && (
                <video
                  ref={videoRef}
                  src={videoSrc}
                  playsInline
                  preload="metadata"
                  onTimeUpdate={() => {
                    if (isPlayingMotion && videoRef.current) {
                      onTimestampChange(videoRef.current.currentTime);
                    }
                  }}
                  onEnded={() => setIsPlayingMotion(false)}
                  className={`absolute inset-0 w-full h-full object-contain ${
                    isPlayingMotion ? 'opacity-100' : 'opacity-0 pointer-events-none'
                  }`}
                />
              )}

              {!isPlayingMotion && previewDataUrl ? (
                <img
                  src={previewDataUrl}
                  alt="Live style preview frame"
                  className="w-full h-full object-contain select-none"
                />
              ) : !isPlayingMotion && !videoSrc ? (
                <span className="font-mono-tech text-[11px] uppercase tracking-[0.08em] text-[#787670]">
                  MOTION FX STAGE
                </span>
              ) : null}

              {/* Live 60fps /cinetic + haute-motion React Overlay Scaled to Logical Canvas */}
              {activeMotionCues.length > 0 && (
                <div
                  style={{
                    position: 'absolute',
                    left: 0,
                    top: 0,
                    width: logicalW,
                    height: logicalH,
                    transform: `scale(${boxScale})`,
                    transformOrigin: 'top left',
                    pointerEvents: 'none',
                    zIndex: 20,
                  }}
                >
                  {activeMotionCues.map((cue) => (
                    <MotionOverlayRenderer
                      key={cue.id}
                      cue={cue}
                      localSec={timestampSec - cue.start_sec}
                      fps={30}
                      canvasWidth={logicalW}
                      canvasHeight={logicalH}
                    />
                  ))}
                </div>
              )}
            </div>
          </div>
        )}

        {/* Bottom Scrubber & Hardware Control Strip */}
        <div className="px-5 py-3 bg-[#FBFBF9] border-t border-[#E5E4DF] flex flex-wrap items-center gap-3">
          <button
            type="button"
            onClick={() => setIsPlayingMotion((p) => !p)}
            disabled={isIdle}
            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#141413] text-[#FBFBF9] text-[11.5px] font-medium disabled:opacity-40 cursor-pointer"
          >
            {isPlayingMotion ? (
              <>
                <Pause className="w-3 h-3 fill-current" />
                <span>Pause</span>
              </>
            ) : (
              <>
                <Play className="w-3 h-3 fill-current" />
                <span>Play Motion</span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={onToggleRaw}
            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] font-medium text-[#141413] hover:bg-[#F2EFE9] transition-colors cursor-pointer"
          >
            <Eye className="w-3 h-3 text-[#787670]" />
            <span>{showRawVideo ? 'Show Styled VFX' : 'Compare Raw Video'}</span>
          </button>

          <button
            type="button"
            onClick={onRefreshPreview}
            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] font-medium text-[#141413] hover:bg-[#F2EFE9] transition-colors cursor-pointer"
          >
            <RefreshCw className={`w-3 h-3 text-[#787670] ${previewInFlight ? 'animate-spin' : ''}`} />
            <span>Refresh</span>
          </button>

          <div className="flex-1 min-w-[180px] flex items-center gap-3 px-2">
            <input
              type="range"
              min={0}
              max={Math.max(1, durationSec)}
              step={0.03}
              value={timestampSec}
              onChange={(e) => {
                setIsPlayingMotion(false);
                onTimestampChange(parseFloat(e.target.value));
              }}
              className="werk-slider w-full"
            />
          </div>

          <div className="font-mono-tech text-[11px] text-[#787670] tabular-nums">
            <span className="text-[#141413] font-medium">{formatTimecode(timestampSec)}</span>
            <span className="mx-1">/</span>
            <span>{formatTimecode(durationSec)}</span>
          </div>
        </div>
      </div>
    </section>
  );
};
