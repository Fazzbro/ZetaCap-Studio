import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowRight,
  Film,
  Music,
  Pause,
  Play,
  Plus,
  Repeat,
  Scissors,
  Trash2,
} from 'lucide-react';
import lifestyleDeskImg from '../assets/lifestyle-creator-desk.jpg';
import { toAssetUrl } from '../lib/tauri';
import { formatTimecode, type PrepClip } from '../types/studio';

interface PrepStudioViewProps {
  clips: PrepClip[];
  selectedClipId: string | null;
  selectedSegmentIdx: number;
  podcastMode: boolean;
  aggressionDb: number;
  musicPath: string | null;
  musicVolume: number;
  onAddClips: () => void;
  onSelectClip: (clipId: string, segIdx: number) => void;
  onRemoveClip: (clipId: string) => void;
  onUpdateSegment: (clipId: string, segIdx: number, start: number, end: number) => void;
  onSplitSegment: (clipId: string, segIdx: number, splitAtSec?: number) => void;
  onDeleteSegment: (clipId: string, segIdx: number) => void;
  onAutoCutSilences: () => void;
  onTogglePodcastMode: (val: boolean) => void;
  onChangeAggressionDb: (val: number) => void;
  onPickMusic: () => void;
  onClearMusic: () => void;
  onChangeMusicVolume: (val: number) => void;
  onCompileMaster: () => void;
  onSkipToStudio: () => void;
}

type DragTarget = 'in' | 'out' | 'playhead' | null;

export const PrepStudioView: React.FC<PrepStudioViewProps> = ({
  clips,
  selectedClipId,
  selectedSegmentIdx,
  podcastMode,
  aggressionDb,
  musicPath,
  musicVolume,
  onAddClips,
  onSelectClip,
  onRemoveClip,
  onUpdateSegment,
  onSplitSegment,
  onDeleteSegment,
  onAutoCutSilences,
  onTogglePodcastMode,
  onChangeAggressionDb,
  onPickMusic,
  onClearMusic,
  onChangeMusicVolume,
  onCompileMaster,
  onSkipToStudio,
}) => {
  const activeClip = clips.find((c) => c.id === selectedClipId) ?? clips[0] ?? null;
  const activeSeg = activeClip?.segments[selectedSegmentIdx] ?? activeClip?.segments[0] ?? null;

  const videoRef = useRef<HTMLVideoElement | null>(null);
  const trackRef = useRef<HTMLDivElement | null>(null);

  const [isPlaying, setIsPlaying] = useState(false);
  const [loopSegment, setLoopSegment] = useState(true);
  const [currentTime, setCurrentTime] = useState(0);
  const [dragTarget, setDragTarget] = useState<DragTarget>(null);
  const [intrinsicSize, setIntrinsicSize] = useState<[number, number] | null>(null);

  const videoSrc = useMemo(
    () => (activeClip ? toAssetUrl(activeClip.path) : ''),
    [activeClip],
  );

  // Determine orientation from probed dimensions or loaded <video> metadata
  const clipOrientation = useMemo(() => {
    const w = activeClip?.width ?? intrinsicSize?.[0] ?? 16;
    const h = activeClip?.height ?? intrinsicSize?.[1] ?? 9;
    if (w > h * 1.05) return 'landscape';
    if (h > w * 1.05) return 'portrait';
    return 'square';
  }, [activeClip?.width, activeClip?.height, intrinsicSize]);

  // Reset playhead cleanly when switching clips or segments
  useEffect(() => {
    setIsPlaying(false);
    setIntrinsicSize(null);
    if (activeSeg && videoRef.current) {
      videoRef.current.currentTime = activeSeg[0];
      setCurrentTime(activeSeg[0]);
    } else {
      setCurrentTime(0);
    }
  }, [activeClip?.id]);

  const seekVideoTo = useCallback((sec: number) => {
    const clamped = Math.max(0, sec);
    setCurrentTime(clamped);
    if (videoRef.current && Number.isFinite(clamped)) {
      videoRef.current.currentTime = clamped;
    }
  }, []);

  const togglePlay = useCallback(() => {
    const v = videoRef.current;
    if (!v || !activeClip) return;
    if (v.paused) {
      if (activeSeg && (v.currentTime < activeSeg[0] || v.currentTime >= activeSeg[1] - 0.03)) {
        v.currentTime = activeSeg[0];
      }
      v.play().then(() => setIsPlaying(true)).catch(() => setIsPlaying(false));
    } else {
      v.pause();
      setIsPlaying(false);
    }
  }, [activeClip, activeSeg]);

  const handleTimeUpdate = () => {
    const v = videoRef.current;
    if (!v) return;
    const t = v.currentTime;
    setCurrentTime(t);
    if (activeSeg && !v.paused && t >= activeSeg[1]) {
      if (loopSegment) {
        v.currentTime = activeSeg[0];
      } else {
        v.pause();
        v.currentTime = activeSeg[1];
        setIsPlaying(false);
      }
    }
  };

  // Interactive Pointer Dragging on Timeline Track (In handle, Out handle, or Playhead)
  const timeFromPointerX = useCallback(
    (clientX: number): number => {
      if (!trackRef.current || !activeClip) return 0;
      const rect = trackRef.current.getBoundingClientRect();
      const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / Math.max(1, rect.width)));
      return Number((ratio * activeClip.durationSec).toFixed(2));
    },
    [activeClip],
  );

  const applyDragAt = useCallback(
    (target: DragTarget, clientX: number) => {
      if (!activeClip || !activeSeg || !target) return;
      const t = timeFromPointerX(clientX);
      const minGap = 0.15;
      if (target === 'in') {
        const nextIn = Math.min(t, Math.max(0, activeSeg[1] - minGap));
        onUpdateSegment(activeClip.id, selectedSegmentIdx, nextIn, activeSeg[1]);
        seekVideoTo(nextIn);
      } else if (target === 'out') {
        const nextOut = Math.max(t, Math.min(activeClip.durationSec, activeSeg[0] + minGap));
        onUpdateSegment(activeClip.id, selectedSegmentIdx, activeSeg[0], nextOut);
        seekVideoTo(nextOut);
      } else if (target === 'playhead') {
        seekVideoTo(t);
      }
    },
    [activeClip, activeSeg, selectedSegmentIdx, timeFromPointerX, onUpdateSegment, seekVideoTo],
  );

  useEffect(() => {
    if (!dragTarget) return;
    const handleMove = (e: PointerEvent) => applyDragAt(dragTarget, e.clientX);
    const handleUp = () => setDragTarget(null);
    window.addEventListener('pointermove', handleMove);
    window.addEventListener('pointerup', handleUp);
    return () => {
      window.removeEventListener('pointermove', handleMove);
      window.removeEventListener('pointerup', handleUp);
    };
  }, [dragTarget, applyDragAt]);

  const dur = Math.max(0.1, activeClip?.durationSec ?? 1);
  const segInPct = activeSeg ? (activeSeg[0] / dur) * 100 : 0;
  const segOutPct = activeSeg ? (activeSeg[1] / dur) * 100 : 100;
  const playheadPct = Math.min(100, Math.max(0, (currentTime / dur) * 100));

  const playerBoxClass =
    clipOrientation === 'portrait'
      ? 'aspect-[9/16] h-[440px] w-auto max-w-full mx-auto'
      : clipOrientation === 'square'
        ? 'aspect-square h-[380px] w-auto max-w-full mx-auto'
        : 'aspect-video w-full';

  return (
    <section className="space-y-10">
      {/* Editorial Header */}
      <div className="flex flex-col md:flex-row md:items-end justify-between gap-4">
        <div>
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.08em] text-[#787670]">
            PRE-PRODUCTION ASSEMBLY
          </span>
          <h1 className="text-[28px] md:text-[32px] font-medium leading-[1.12] tracking-[-0.03em] text-[#141413] mt-1">
            Trim dead air before
            <br />
            caption rendering begins.
          </h1>
        </div>
        <div className="flex items-center gap-2.5">
          <button
            type="button"
            onClick={onSkipToStudio}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[12px] font-medium text-[#141413] hover:bg-[#F2EFE9] cursor-pointer"
          >
            <span>Open Caption Studio</span>
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onCompileMaster}
            disabled={clips.length === 0}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[#E5DFC5] text-[#181816] text-[12px] font-medium hover:bg-[#DBD3B2] disabled:opacity-40 cursor-pointer"
          >
            <Film className="w-3.5 h-3.5" />
            <span>Compile Master</span>
          </button>
        </div>
      </div>

      {/* 2-Column Editorial Workbench: Interactive Video Trimmer Left + Sequence Controls Right */}
      <div className="grid grid-cols-1 lg:grid-cols-[1.15fr_1fr] gap-8 items-start">
        {/* Left: Interactive Video Player + Visual Range Trimmer */}
        {!activeClip ? (
          <div className="relative aspect-square w-full max-w-[420px] mx-auto rounded-[20px] overflow-hidden border border-[#E5E4DF] flex items-center justify-center p-8">
            <img
              src={lifestyleDeskImg}
              alt="Creator editing video at oak desk"
              className="absolute inset-0 w-full h-full object-cover"
            />
            <div className="relative z-10 w-full max-w-[245px] rounded-[12px] bg-[#FFFFFF]/95 backdrop-blur-md border border-[#141413]/[0.08] p-4 shadow-[0_18px_38px_rgba(20,20,19,0.18)] space-y-3">
              <div className="flex items-center justify-between">
                <span className="font-mono-tech text-[9.5px] uppercase tracking-[0.06em] text-[#787670]">
                  INTERACTIVE TRIMMER
                </span>
                <span className="font-mono-tech text-[10px] text-[#141413]">0 clips</span>
              </div>
              <p className="text-[11.5px] text-[#787670] leading-[1.45]">
                Load a video to scrub frame-by-frame, set In/Out trim handles, or auto-cut silences.
              </p>
              <div className="flex items-center gap-2 pt-0.5">
                <button
                  type="button"
                  onClick={onAddClips}
                  className="px-3 py-1 rounded-full bg-[#E5DFC5] text-[#181816] text-[11px] font-medium hover:bg-[#DBD3B2] cursor-pointer"
                >
                  + Add Clips
                </button>
              </div>
            </div>
          </div>
        ) : (
          <div className="rounded-[20px] border border-[#E5E4DF] bg-[#FFFFFF] overflow-hidden shadow-[0_12px_32px_-8px_rgba(20,20,19,0.05)]">
            {/* Monitor Bay with Dynamic Aspect Ratio */}
            <div className="bg-[#F2EFE9]/70 p-5 flex flex-col items-center justify-center">
              <div className="w-full flex items-center justify-between gap-2 mb-3">
                <span className="font-mono-tech text-[10px] px-2.5 py-0.5 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[#141413] truncate max-w-[240px]">
                  {activeClip.filename}
                </span>
                <span className="font-mono-tech text-[10px] px-2.5 py-0.5 rounded-full bg-[#141413] text-[#E5DFC5]">
                  {clipOrientation.toUpperCase()}
                  {activeClip.width && activeClip.height
                    ? ` · ${activeClip.width}×${activeClip.height}`
                    : ''}
                </span>
              </div>

              <div
                onClick={togglePlay}
                className={`${playerBoxClass} bg-[#0F0F0E] rounded-[12px] border border-[#141413]/20 overflow-hidden flex items-center justify-center relative cursor-pointer group`}
              >
                <video
                  ref={videoRef}
                  src={videoSrc}
                  playsInline
                  preload="metadata"
                  onLoadedMetadata={(e) => {
                    const vid = e.currentTarget;
                    if (vid.videoWidth && vid.videoHeight) {
                      setIntrinsicSize([vid.videoWidth, vid.videoHeight]);
                    }
                    if (activeSeg) {
                      vid.currentTime = activeSeg[0];
                    }
                  }}
                  onTimeUpdate={handleTimeUpdate}
                  onEnded={() => setIsPlaying(false)}
                  className="w-full h-full object-contain"
                />

                {!isPlaying && (
                  <div className="absolute inset-0 flex items-center justify-center bg-black/15 opacity-0 group-hover:opacity-100 transition-opacity">
                    <div className="w-11 h-11 rounded-full bg-[#FFFFFF]/95 text-[#141413] flex items-center justify-center shadow-lg">
                      <Play className="w-4 h-4 fill-current ml-0.5" />
                    </div>
                  </div>
                )}
              </div>
            </div>

            {/* Interactive Visual Timeline & Dual-Handle Range Trimmer */}
            <div className="p-4 bg-[#FBFBF9] border-t border-[#E5E4DF] space-y-3">
              {/* Transport Row */}
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={togglePlay}
                    className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#141413] text-[#FBFBF9] text-[11.5px] font-medium cursor-pointer"
                  >
                    {isPlaying ? (
                      <>
                        <Pause className="w-3 h-3 fill-current" />
                        <span>Pause</span>
                      </>
                    ) : (
                      <>
                        <Play className="w-3 h-3 fill-current" />
                        <span>Play Cut</span>
                      </>
                    )}
                  </button>

                  <button
                    type="button"
                    onClick={() => setLoopSegment((v) => !v)}
                    className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full border text-[11px] font-medium cursor-pointer ${
                      loopSegment
                        ? 'bg-[#E5DFC5] border-[#181816]/20 text-[#181816]'
                        : 'bg-[#FFFFFF] border-[#E5E4DF] text-[#787670]'
                    }`}
                  >
                    <Repeat className="w-3 h-3" />
                    <span>Loop</span>
                  </button>
                </div>

                <div className="font-mono-tech text-[11px] text-[#787670] tabular-nums">
                  <span className="text-[#141413] font-medium">{formatTimecode(currentTime)}</span>
                  <span className="mx-1">/</span>
                  <span>{formatTimecode(activeClip.durationSec)}</span>
                  {activeSeg && (
                    <span className="ml-2 text-[#141413]">
                      (Cut {(activeSeg[1] - activeSeg[0]).toFixed(2)}s)
                    </span>
                  )}
                </div>
              </div>

              {/* Dual-Handle Timeline Track */}
              <div
                ref={trackRef}
                onPointerDown={(e) => {
                  const t = timeFromPointerX(e.clientX);
                  seekVideoTo(t);
                  setDragTarget('playhead');
                }}
                className="relative h-10 rounded-[8px] bg-[#E5E4DF] border border-[#D4D1C8] overflow-hidden select-none cursor-pointer touch-none"
              >
                {/* All non-active kept segments shown clearly and clickable */}
                {activeClip.segments.map(([s, e], idx) => {
                  if (idx === selectedSegmentIdx) return null;
                  const l = (s / dur) * 100;
                  const w = Math.max(0.8, ((e - s) / dur) * 100);
                  return (
                    <button
                      key={idx}
                      type="button"
                      onPointerDown={(ev) => ev.stopPropagation()}
                      onClick={(ev) => {
                        ev.stopPropagation();
                        onSelectClip(activeClip.id, idx);
                        seekVideoTo(s);
                      }}
                      style={{ left: `${l}%`, width: `${w}%` }}
                      title={`Select kept segment #${idx + 1} (${s.toFixed(1)}s–${e.toFixed(1)}s)`}
                      className="absolute top-1 bottom-1 rounded-[5px] bg-[#FFFFFF] border border-[#141413]/45 hover:border-[#141413] z-10 flex items-center justify-center overflow-hidden cursor-pointer"
                    >
                      <span className="font-mono-tech text-[9px] text-[#141413] font-medium px-1 truncate">
                        #{idx + 1}
                      </span>
                    </button>
                  );
                })}

                {/* Active Selected Segment Highlight */}
                {activeSeg && (
                  <div
                    style={{
                      left: `${segInPct}%`,
                      width: `${Math.max(0.8, segOutPct - segInPct)}%`,
                    }}
                    className="absolute inset-y-0 bg-[#E5DFC5] border-y-2 border-[#141413] pointer-events-none"
                  />
                )}

                {/* Left (In) Drag Handle */}
                {activeSeg && (
                  <div
                    role="slider"
                    aria-label="Trim start"
                    aria-valuenow={activeSeg[0]}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      setDragTarget('in');
                    }}
                    style={{ left: `calc(${segInPct}% - 7px)` }}
                    className="absolute inset-y-0 w-[14px] bg-[#141413] rounded-l-[6px] flex items-center justify-center cursor-ew-resize z-20 hover:bg-[#2A2A27]"
                    title="Drag to set trim Start (In)"
                  >
                    <span className="w-[2px] h-4 bg-[#E5DFC5] rounded-full" />
                  </div>
                )}

                {/* Right (Out) Drag Handle */}
                {activeSeg && (
                  <div
                    role="slider"
                    aria-label="Trim end"
                    aria-valuenow={activeSeg[1]}
                    onPointerDown={(e) => {
                      e.stopPropagation();
                      setDragTarget('out');
                    }}
                    style={{ left: `calc(${segOutPct}% - 7px)` }}
                    className="absolute inset-y-0 w-[14px] bg-[#141413] rounded-r-[6px] flex items-center justify-center cursor-ew-resize z-20 hover:bg-[#2A2A27]"
                    title="Drag to set trim End (Out)"
                  >
                    <span className="w-[2px] h-4 bg-[#E5DFC5] rounded-full" />
                  </div>
                )}

                {/* Live Playhead Needle */}
                <div
                  style={{ left: `${playheadPct}%` }}
                  className="absolute inset-y-0 w-[2px] bg-[#B91C1C] z-30 pointer-events-none"
                >
                  <div className="w-2.5 h-2.5 -ml-[4px] -mt-0.5 rounded-full bg-[#B91C1C]" />
                </div>
              </div>

              {/* Precision In / Out / Split Bar */}
              {activeSeg && (
                <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => {
                        const nextIn = Math.min(currentTime, Math.max(0, activeSeg[1] - 0.15));
                        onUpdateSegment(
                          activeClip.id,
                          selectedSegmentIdx,
                          Number(nextIn.toFixed(2)),
                          activeSeg[1],
                        );
                      }}
                      className="px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium hover:bg-[#F2EFE9] cursor-pointer"
                    >
                      Set In [Playhead]
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        const nextOut = Math.max(
                          currentTime,
                          Math.min(activeClip.durationSec, activeSeg[0] + 0.15),
                        );
                        onUpdateSegment(
                          activeClip.id,
                          selectedSegmentIdx,
                          activeSeg[0],
                          Number(nextOut.toFixed(2)),
                        );
                      }}
                      className="px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium hover:bg-[#F2EFE9] cursor-pointer"
                    >
                      Set Out [Playhead]
                    </button>
                  </div>

                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => {
                        if (videoRef.current && !videoRef.current.paused) {
                          videoRef.current.pause();
                          setIsPlaying(false);
                        }
                        onSplitSegment(activeClip.id, selectedSegmentIdx, currentTime);
                      }}
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium hover:bg-[#F2EFE9] cursor-pointer"
                    >
                      <Scissors className="w-3 h-3" />
                      <span>Split at Playhead</span>
                    </button>

                    <button
                      type="button"
                      disabled={activeClip.segments.length <= 1}
                      onClick={() => onDeleteSegment(activeClip.id, selectedSegmentIdx)}
                      title={
                        activeClip.segments.length <= 1
                          ? 'Cannot delete the only remaining segment'
                          : `Delete segment #${selectedSegmentIdx + 1}`
                      }
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[#FDF2F2] border border-[#E5C5C5] text-[11px] font-medium text-[#7A1E1E] hover:bg-[#FCE6E6] disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>Delete Segment #{selectedSegmentIdx + 1}</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        {/* Right: Clean Stone & Lavender Sequence Workbench */}
        <div className="space-y-4">
          <div className="rounded-[16px] bg-[#F2EFE9] border border-[#E5E4DF] p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-[15px] font-medium text-[#141413]">
                Auto-Cut Silences &amp; BGM Bed
              </h2>
              <button
                type="button"
                onClick={onAutoCutSilences}
                disabled={!activeClip}
                className="px-3 py-1 rounded-full bg-[#141413] text-[#FBFBF9] text-[11px] font-medium disabled:opacity-40 cursor-pointer"
              >
                Auto-Cut Silences
              </button>
            </div>

            <label className="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[#141413] cursor-pointer">
              <input
                type="checkbox"
                checked={podcastMode}
                onChange={(e) => onTogglePodcastMode(e.target.checked)}
                className="accent-[#141413]"
              />
              <span>Podcast Whisper Mode (AI word boundaries)</span>
            </label>

            {!podcastMode && (
              <div className="flex items-center justify-between gap-4">
                <span className="text-[12px] text-[#787670]">Silence Gate (dB)</span>
                <div className="flex items-center gap-3 flex-1 max-w-[220px]">
                  <input
                    type="range"
                    min={-55}
                    max={-15}
                    step={1}
                    value={aggressionDb}
                    onChange={(e) => onChangeAggressionDb(parseInt(e.target.value, 10))}
                    className="werk-slider w-full"
                  />
                  <span className="font-mono-tech text-[11px] text-[#141413] w-14 whitespace-nowrap text-right">
                    {aggressionDb} dB
                  </span>
                </div>
              </div>
            )}

            <div className="pt-3 border-t border-[#E5E4DF] flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <Music className="w-3.5 h-3.5 text-[#787670]" />
                <span className="text-[12px] font-medium text-[#141413]">
                  {musicPath ? musicPath.split(/[\\/]/).pop() : 'No background track'}
                </span>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onPickMusic}
                  className="px-3 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium cursor-pointer"
                >
                  Select BGM
                </button>
                {musicPath && (
                  <button
                    type="button"
                    onClick={onClearMusic}
                    className="text-[11px] text-[#787670] hover:text-[#141413] cursor-pointer"
                  >
                    Clear
                  </button>
                )}
              </div>
            </div>

            {musicPath && (
              <div className="flex items-center justify-between gap-4">
                <span className="text-[12px] text-[#787670]">BGM Mix Gain</span>
                <div className="flex items-center gap-3 flex-1 max-w-[220px]">
                  <input
                    type="range"
                    min={0.02}
                    max={0.6}
                    step={0.02}
                    value={musicVolume}
                    onChange={(e) => onChangeMusicVolume(parseFloat(e.target.value))}
                    className="werk-slider w-full"
                  />
                  <span className="font-mono-tech text-[11px] text-[#141413] w-10 text-right">
                    {Math.round(musicVolume * 100)}%
                  </span>
                </div>
              </div>
            )}
          </div>

          {/* Lavender-Ice Clip Queue Card */}
          <div className="rounded-[16px] bg-[#F3F2FA] border border-[#E5E4DF] p-5 space-y-3">
            <div className="flex items-center justify-between">
              <span className="font-mono-tech text-[10px] uppercase tracking-[0.06em] text-[#787670]">
                CLIP TIMELINE QUEUE
              </span>
              <button
                type="button"
                onClick={onAddClips}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium cursor-pointer"
              >
                <Plus className="w-3 h-3" />
                <span>Add Video</span>
              </button>
            </div>

            {clips.length === 0 ? (
              <p className="text-[12px] text-[#787670] py-4">
                Add one or more clips to trim, auto-cut silences, and concatenate into a master edit.
              </p>
            ) : (
              <div className="space-y-2 max-h-[240px] overflow-y-auto pr-1">
                {clips.map((clip) => (
                  <div
                    key={clip.id}
                    className="rounded-[10px] bg-[#FFFFFF] border border-[#E5E4DF] p-3 space-y-2"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-[12px] font-medium text-[#141413] truncate max-w-[230px]">
                        {clip.filename}
                      </span>
                      <div className="flex items-center gap-2">
                        <span className="font-mono-tech text-[10.5px] text-[#787670]">
                          {formatTimecode(clip.durationSec)}
                        </span>
                        <button
                          type="button"
                          onClick={() => onRemoveClip(clip.id)}
                          className="text-[#787670] hover:text-[#141413] cursor-pointer"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>

                    <div className="flex flex-wrap gap-1.5">
                      {clip.segments.map(([s, e], sIdx) => {
                        const isSel =
                          activeClip?.id === clip.id && selectedSegmentIdx === sIdx;
                        return (
                          <button
                            key={sIdx}
                            type="button"
                            onClick={() => {
                              onSelectClip(clip.id, sIdx);
                              seekVideoTo(s);
                            }}
                            className={`px-2 py-0.5 rounded-full font-mono-tech text-[10px] border cursor-pointer ${
                              isSel
                                ? 'bg-[#141413] text-[#FBFBF9] border-[#141413]'
                                : 'bg-[#FBFBF9] text-[#787670] border-[#E5E4DF]'
                            }`}
                          >
                            #{sIdx + 1} {s.toFixed(1)}s–{e.toFixed(1)}s
                          </button>
                        );
                      })}
                    </div>
                  </div>
                ))}
              </div>
            )}

            {activeClip && activeSeg && (
              <div className="pt-3 border-t border-[#E5E4DF] flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-[11.5px]">
                  <span className="text-[#787670]">Start</span>
                  <input
                    type="number"
                    step={0.1}
                    min={0}
                    max={activeSeg[1]}
                    value={Number(activeSeg[0].toFixed(2))}
                    onChange={(e) => {
                      const val = parseFloat(e.target.value) || 0;
                      onUpdateSegment(activeClip.id, selectedSegmentIdx, val, activeSeg[1]);
                      seekVideoTo(val);
                    }}
                    className="w-16 px-2 py-0.5 rounded bg-[#FFFFFF] border border-[#E5E4DF] font-mono-tech text-[11px]"
                  />
                  <span className="text-[#787670]">End</span>
                  <input
                    type="number"
                    step={0.1}
                    min={activeSeg[0]}
                    max={activeClip.durationSec}
                    value={Number(activeSeg[1].toFixed(2))}
                    onChange={(e) => {
                      const val = parseFloat(e.target.value) || activeClip.durationSec;
                      onUpdateSegment(activeClip.id, selectedSegmentIdx, activeSeg[0], val);
                      seekVideoTo(val);
                    }}
                    className="w-16 px-2 py-0.5 rounded bg-[#FFFFFF] border border-[#E5E4DF] font-mono-tech text-[11px]"
                  />
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
};
