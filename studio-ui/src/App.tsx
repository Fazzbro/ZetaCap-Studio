import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { TopStudioNav } from './components/TopStudioNav';
import { CinemaStageCard } from './components/CinemaStageCard';
import { PresetStrip } from './components/PresetStrip';
import { ControlDeck } from './components/ControlDeck';
import { WordMatrixEditor } from './components/WordMatrixEditor';
import { PrepStudioView } from './components/PrepStudioView';
import { CapabilitiesFooter } from './components/CapabilitiesFooter';
import {
  analyzeFaceTrackingCmd,
  cancelActiveJobCmd,
  checkClaudeMcpStatusCmd,
  checkSilencesCmd,
  compilePrepVideosCmd,
  fetchInitialState,
  getGeminiApiKeyStatusCmd,
  importCustomFontCmd,
  loadPresetCmd,
  openFolderCmd,
  pickFilesDialog,
  probeVideoCmd,
  registerClaudeMcpCmd,
  renderFinalVideoCmd,
  renderStylePreviewCmd,
  replaceWordsCmd,
  saveFileDialog,
  saveGeminiApiKeyCmd,
  savePresetCmd,
  subscribeProgress,
  transcribeVideoCmd,
  type McpStatusDto,
} from './lib/tauri';
import {
  DEFAULT_RENDER_SETTINGS,
  type PrepClip,
  type PresetInfo,
  type ProgressEventPayload,
  type RenderSettings,
  type ScreenMode,
  type SettingsTab,
  type WordRow,
  wordRowsToEnginePayload,
} from './types/studio';

export function App() {
  const [screen, setScreen] = useState<ScreenMode>('prep');
  const [activeTab, setActiveTab] = useState<SettingsTab>('typography');

  const [settings, setSettings] = useState<RenderSettings>(DEFAULT_RENDER_SETTINGS);
  const [presets, setPresets] = useState<PresetInfo[]>([]);
  const [activePresetName, setActivePresetName] = useState<string | null>(null);
  const [builtinFonts, setBuiltinFonts] = useState<string[]>([
    'Poppins Bold',
    'Helvetica Bold',
    'SF Pro Display',
    'Fraunces',
  ]);
  const [outputDir, setOutputDir] = useState('output');
  const [whisperDir, setWhisperDir] = useState('~/.zetacap/ai_models/whisper');

  // Interactive Word Editor + Undo/Redo History
  const [rows, setRows] = useState<WordRow[]>([]);
  const [undoStack, setUndoStack] = useState<WordRow[][]>([]);
  const [redoStack, setRedoStack] = useState<WordRow[][]>([]);
  const [selectedIndices, setSelectedIndices] = useState<number[]>([]);

  // Live Preview State
  const [previewDataUrl, setPreviewDataUrl] = useState('');
  const [previewSize, setPreviewSize] = useState<[number, number] | null>(null);
  const [captionSummary, setCaptionSummary] = useState('');
  const [previewInFlight, setPreviewInFlight] = useState(false);
  const [showRawVideo, setShowRawVideo] = useState(false);
  const [timestampSec, setTimestampSec] = useState(0);
  const [durationSec, setDurationSec] = useState(12);

  // Prep Studio State
  const [prepClips, setPrepClips] = useState<PrepClip[]>([]);
  const [selectedPrepId, setSelectedPrepId] = useState<string | null>(null);
  const [selectedPrepSegIdx, setSelectedPrepSegIdx] = useState(0);
  const [podcastMode, setPodcastMode] = useState(false);
  const [aggressionDb, setAggressionDb] = useState(-35);
  const [bgmPath, setBgmPath] = useState<string | null>(null);
  const [bgmVolume, setBgmVolume] = useState(0.18);

  // Background Jobs & Editorial Notices
  const [activeJob, setActiveJob] = useState<ProgressEventPayload | null>(null);
  const [notice, setNotice] = useState<{ isError: boolean; text: string } | null>(null);
  const [mcpStatus, setMcpStatus] = useState<McpStatusDto | null>(null);
  const [geminiKeySaved, setGeminiKeySaved] = useState(false);

  const previewTimerRef = useRef<number | null>(null);
  const previewGenRef = useRef(0);

  const showNotice = useCallback((isError: boolean, text: string) => {
    setNotice({ isError, text });
  }, []);

  // Load initial backend config + presets + progress subscription
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    fetchInitialState()
      .then((dto) => {
        setSettings(dto.default_settings);
        setPresets(dto.presets);
        if (dto.builtin_fonts.length > 0) setBuiltinFonts(dto.builtin_fonts);
        setOutputDir(dto.output_dir);
        setWhisperDir(dto.whisper_dir);
      })
      .catch((err) => showNotice(true, String(err)));

    subscribeProgress((payload) => setActiveJob(payload)).then((fn) => {
      unlisten = fn;
    });

    checkClaudeMcpStatusCmd()
      .then((status) => setMcpStatus(status))
      .catch(() => {});

    getGeminiApiKeyStatusCmd()
      .then((saved) => setGeminiKeySaved(saved))
      .catch(() => {});

    return () => {
      if (unlisten) unlisten();
    };
  }, [showNotice]);

  // Execute live preview render against `zetacap-vfx` + `zetacap-media`
  const triggerPreviewNow = useCallback(
    async (
      customSettings?: RenderSettings,
      customRows?: WordRow[],
      customTs?: number,
      customRaw?: boolean,
    ) => {
      const gen = ++previewGenRef.current;
      const effSettings = customSettings ?? settings;
      const effRows = customRows ?? rows;
      const effTs = customTs ?? timestampSec;
      const effRaw = customRaw ?? showRawVideo;

      const { words, overrides } = wordRowsToEnginePayload(effRows);
      setPreviewInFlight(true);
      try {
        const res = await renderStylePreviewCmd({
          settings: effSettings,
          words,
          overrides,
          timestampSec: effTs,
          showRawVideo: effRaw,
        });
        if (gen === previewGenRef.current) {
          if (res.image_data_url) setPreviewDataUrl(res.image_data_url);
          setPreviewSize([res.width, res.height]);
          setCaptionSummary(res.caption_summary);
          if (res.video_duration_sec && res.video_duration_sec > 0) {
            setDurationSec(res.video_duration_sec);
          }
        }
      } catch (err) {
        if (gen === previewGenRef.current) {
          showNotice(true, `Preview error: ${String(err)}`);
        }
      } finally {
        if (gen === previewGenRef.current) {
          setPreviewInFlight(false);
        }
      }
    },
    [settings, rows, timestampSec, showRawVideo, showNotice],
  );

  // Debounced auto-preview when parameters or word matrix change (only after media or sample rendered)
  useEffect(() => {
    if (!settings.input_video && !previewDataUrl) return;
    if (previewTimerRef.current) window.clearTimeout(previewTimerRef.current);
    previewTimerRef.current = window.setTimeout(() => {
      triggerPreviewNow();
    }, 550);
    return () => {
      if (previewTimerRef.current) window.clearTimeout(previewTimerRef.current);
    };
  }, [settings, rows, timestampSec, showRawVideo, previewDataUrl, triggerPreviewNow]);

  const patchSettings = useCallback((patch: Partial<RenderSettings>) => {
    setSettings((prev) => ({ ...prev, ...patch }));
  }, []);

  const pushHistoryAndSetRows = useCallback(
    (updater: (prev: WordRow[]) => WordRow[]) => {
      setRows((prev) => {
        setUndoStack((u) => [...u.slice(-60), prev]);
        setRedoStack([]);
        return updater(prev);
      });
    },
    [],
  );

  const handleUndo = useCallback(() => {
    setUndoStack((u) => {
      if (u.length === 0) return u;
      const last = u[u.length - 1];
      setRedoStack((r) => [...r, rows]);
      setRows(last);
      return u.slice(0, -1);
    });
  }, [rows]);

  const handleRedo = useCallback(() => {
    setRedoStack((r) => {
      if (r.length === 0) return r;
      const next = r[r.length - 1];
      setUndoStack((u) => [...u, rows]);
      setRows(next);
      return r.slice(0, -1);
    });
  }, [rows]);

  const detectAspectLabel = (width: number, height: number): string => {
    if (width > height * 1.05) return '16:9 (YouTube)';
    if (height > width * 1.05) return '9:16 (TikTok/Reels)';
    return '1:1 (Square)';
  };

  // --- Media & Dialog Actions ---
  const handlePickVideo = async () => {
    const picked = await pickFilesDialog({
      title: 'Select Input Video(s)',
      multiple: true,
      filters: [{ name: 'Video Files', extensions: ['mp4', 'mov', 'avi', 'mkv'] }],
    });
    if (picked.length === 0) return;
    const joined = picked.join('; ');
    let nextSettings = { ...settings, input_video: joined };
    try {
      const meta = await probeVideoCmd(picked[0]);
      if (meta.duration_sec > 0) setDurationSec(meta.duration_sec);
      if (meta.width > 0 && meta.height > 0) {
        nextSettings = {
          ...nextSettings,
          audio_aspect: detectAspectLabel(meta.width, meta.height),
        };
      }
    } catch {
      /* ignore probe miss */
    }
    setSettings(nextSettings);
    triggerPreviewNow(nextSettings, rows, timestampSec, showRawVideo);
    showNotice(false, `Loaded ${picked.length} video source(s).`);
  };

  const handlePickAudio = async () => {
    const picked = await pickFilesDialog({
      title: 'Select Input Audio',
      filters: [{ name: 'Audio Files', extensions: ['mp3', 'wav', 'm4a', 'aac'] }],
    });
    if (picked.length > 0) patchSettings({ input_audio: picked[0] });
  };

  const handlePickCustomFont = async (isSecondary: boolean) => {
    const picked = await pickFilesDialog({
      title: 'Add Custom / Non-English Font (.ttf / .otf / .ttc)',
      filters: [{ name: 'Fonts', extensions: ['ttf', 'otf', 'ttc'] }],
    });
    if (picked.length === 0) return;
    try {
      const res = await importCustomFontCmd(picked[0]);
      setBuiltinFonts((prev) =>
        res.available_fonts.length > 0
          ? res.available_fonts
          : Array.from(new Set([...prev, res.font_name])),
      );
      patchSettings(
        isSecondary
          ? { font_preset_choice_2: res.font_name, font_file_2: res.installed_path }
          : { font_preset_dropdown: res.font_name, font_upload: res.installed_path },
      );
      showNotice(false, `Added font "${res.font_name}" to ZetaCap Font Library.`);
    } catch (err) {
      showNotice(true, String(err));
    }
  };

  const handlePickLut = async () => {
    const picked = await pickFilesDialog({
      title: 'Select 3D LUT (.cube)',
      filters: [{ name: '3D LUT', extensions: ['cube'] }],
    });
    if (picked.length > 0) patchSettings({ custom_lut_path: picked[0] });
  };

  const handlePickSfxFile = async () => {
    const picked = await pickFilesDialog({
      title: 'Select Custom SFX (.wav / .mp3)',
      filters: [{ name: 'Audio SFX', extensions: ['wav', 'mp3', 'm4a'] }],
    });
    if (picked.length > 0) patchSettings({ sfx_upload_file: picked[0] });
  };

  const handleApplyPreset = async (nameOrPath: string) => {
    try {
      const [label, loaded] = await loadPresetCmd(nameOrPath);
      const merged: RenderSettings = {
        ...loaded,
        input_video: settings.input_video,
        input_audio: settings.input_audio,
      };
      setSettings(merged);
      setActivePresetName(label);
      triggerPreviewNow(merged, rows, timestampSec, showRawVideo);
      showNotice(false, `Applied preset "${label}".`);
    } catch (err) {
      showNotice(true, String(err));
    }
  };

  const handleOpenPresetFile = async () => {
    const picked = await pickFilesDialog({
      title: 'Open ZetaCap Workspace / Preset',
      filters: [{ name: 'ZetaCap Presets', extensions: ['zeta', 'json'] }],
    });
    if (picked.length > 0) {
      await handleApplyPreset(picked[0]);
    }
  };

  const handleSavePresetFile = async () => {
    const dest = await saveFileDialog({
      title: 'Save ZetaCap Workspace (.zeta)',
      defaultPath: 'workspace.zeta',
      filters: [
        { name: 'Zeta Bundle', extensions: ['zeta'] },
        { name: 'JSON Preset', extensions: ['json'] },
      ],
    });
    if (!dest) return;
    try {
      const saved = await savePresetCmd(dest, settings);
      showNotice(false, `Saved workspace to ${saved}`);
    } catch (err) {
      showNotice(true, String(err));
    }
  };

  const handleResetWorkspace = () => {
    setSettings({
      ...DEFAULT_RENDER_SETTINGS,
      input_video: settings.input_video,
      input_audio: settings.input_audio,
    });
    setActivePresetName(null);
    showNotice(false, 'Reset workspace styles to defaults.');
  };

  const handleTranscribe = async () => {
    const target =
      settings.input_video?.split(';')[0]?.trim() || settings.input_audio || '';
    if (!target) {
      showNotice(true, 'Please select a video or audio source before transcribing.');
      return;
    }
    const modelSize = settings.accuracy_level.toLowerCase().includes('fast') ? 'tiny' : 'small';
    const isGemini = settings.transcription_backend.toLowerCase().includes('gemini');
    setActiveJob({
      job: 'transcription',
      fraction: 0.1,
      message: isGemini ? 'Running Gemini Transcribe 1...' : 'Running Whisper AI...',
    });
    try {
      const words = await transcribeVideoCmd(
        target,
        modelSize,
        settings.transcription_backend,
        settings.custom_vocabulary,
      );
      const nextRows: WordRow[] = words.map((w, idx) => ({
        id: idx,
        word: w.text,
        start: w.start,
        end: w.end,
        color: 'Default',
        font: 'None',
        x_nudge: 0,
        y_nudge: 0,
        rotoscope: 'Normal (Default)',
      }));
      pushHistoryAndSetRows(() => nextRows);
      setSelectedIndices([]);
      showNotice(false, `Transcribed ${nextRows.length} words.`);
    } catch (err) {
      showNotice(true, String(err));
    } finally {
      setActiveJob(null);
    }
  };

  const handleAnalyzeFaceTracking = async () => {
    const target = settings.input_video?.split(';')[0]?.trim();
    if (!target) {
      showNotice(true, 'Select an input video first to run YuNet face tracking.');
      return;
    }
    setActiveJob({ job: 'face_tracking', fraction: 0.15, message: 'Detecting face anchors...' });
    try {
      const keyframes = await analyzeFaceTrackingCmd(target, settings);
      showNotice(false, `Computed ${keyframes.length} auto-zoom camera keyframes.`);
    } catch (err) {
      showNotice(true, String(err));
    } finally {
      setActiveJob(null);
    }
  };

  const handleRenderFinal = async () => {
    if (!settings.input_video && !settings.input_audio) {
      showNotice(true, 'Load an input video or audio file first.');
      return;
    }
    const { words, overrides } = wordRowsToEnginePayload(rows);
    setActiveJob({ job: 'render', fraction: 0.05, message: 'Initializing 3D VFX pipeline...' });
    try {
      const outPath = await renderFinalVideoCmd(settings, words, overrides);
      showNotice(false, `Render complete: ${outPath}`);
    } catch (err) {
      showNotice(true, String(err));
    } finally {
      setActiveJob(null);
    }
  };

  // --- Prep Studio Handlers ---
  const handleAddPrepClips = async () => {
    const picked = await pickFilesDialog({
      title: 'Add Prep Studio Video Clips',
      multiple: true,
      filters: [{ name: 'Video Files', extensions: ['mp4', 'mov', 'avi', 'mkv'] }],
    });
    if (picked.length === 0) return;
    const added: PrepClip[] = [];
    for (const p of picked) {
      let dur = 10.0;
      let width: number | undefined;
      let height: number | undefined;
      try {
        const meta = await probeVideoCmd(p);
        if (meta.duration_sec > 0) dur = meta.duration_sec;
        if (meta.width > 0 && meta.height > 0) {
          width = meta.width;
          height = meta.height;
        }
      } catch {
        /* fallback */
      }
      added.push({
        id: `${p}-${Date.now()}-${Math.random()}`,
        path: p,
        filename: p.split(/[\\/]/).pop() ?? p,
        durationSec: dur,
        width,
        height,
        segments: [[0, dur]],
      });
    }
    setPrepClips((prev) => {
      const next = [...prev, ...added];
      if (!selectedPrepId && added[0]) setSelectedPrepId(added[0].id);
      return next;
    });
  };

  const handleAutoCutSilences = async () => {
    const active = prepClips.find((c) => c.id === selectedPrepId) ?? prepClips[0];
    if (!active) return;
    setActiveJob({ job: 'silence', fraction: 0.25, message: 'Analyzing audio silence floor...' });
    try {
      const segments = await checkSilencesCmd(active.path, podcastMode, aggressionDb);
      if (segments.length === 0) {
        showNotice(true, 'No audible speech segments detected at this threshold.');
      } else {
        setPrepClips((prev) =>
          prev.map((c) =>
            c.id === active.id
              ? { ...c, segments: segments.map((s) => [s.start, s.end]) }
              : c,
          ),
        );
        setSelectedPrepSegIdx(0);
        showNotice(false, `Auto-cut extracted ${segments.length} speech segment(s).`);
      }
    } catch (err) {
      showNotice(true, String(err));
    } finally {
      setActiveJob(null);
    }
  };

  const handleCompileMaster = async () => {
    const flatClips = prepClips.flatMap((c) =>
      c.segments.map(([start, end]) => ({ path: c.path, start, end })),
    );
    if (flatClips.length === 0) return;
    setActiveJob({ job: 'compile', fraction: 0.15, message: 'Compiling master edit...' });
    try {
      const compiledPath = await compilePrepVideosCmd(flatClips, bgmPath, bgmVolume);
      let nextSettings = { ...settings, input_video: compiledPath };
      try {
        const meta = await probeVideoCmd(compiledPath);
        if (meta.duration_sec > 0) setDurationSec(meta.duration_sec);
        if (meta.width > 0 && meta.height > 0) {
          nextSettings = {
            ...nextSettings,
            audio_aspect: detectAspectLabel(meta.width, meta.height),
          };
        }
      } catch {
        /* ignore probe miss */
      }
      setSettings(nextSettings);
      setScreen('studio');
      triggerPreviewNow(nextSettings, rows, 0, showRawVideo);
      showNotice(false, `Master video compiled and loaded: ${compiledPath}`);
    } catch (err) {
      showNotice(true, String(err));
    } finally {
      setActiveJob(null);
    }
  };

  const hasMedia = useMemo(
    () => Boolean(settings.input_video || settings.input_audio),
    [settings.input_video, settings.input_audio],
  );

  return (
    <div className="min-h-screen bg-[#FBFBF9] text-[#141413] flex flex-col">
      <TopStudioNav
        screen={screen}
        onScreenChange={setScreen}
        activeJob={activeJob}
        onCancelJob={() => cancelActiveJobCmd()}
        onOpenOutput={() => openFolderCmd(outputDir)}
        onRenderVideo={handleRenderFinal}
        hasMedia={hasMedia}
      />

      {/* Discreet Editorial Status Banner */}
      {notice && (
        <div className="max-w-[1200px] w-full mx-auto px-6 pt-4">
          <div
            className={`px-4 py-2 rounded-full border text-[12px] flex items-center justify-between ${
              notice.isError
                ? 'bg-[#FDF2F2] border-[#E5C5C5] text-[#7A1E1E]'
                : 'bg-[#F2EFE9] border-[#E5E4DF] text-[#141413]'
            }`}
          >
            <span className="truncate">{notice.text}</span>
            <button
              type="button"
              onClick={() => setNotice(null)}
              className="font-mono-tech text-[10px] uppercase tracking-wider text-[#787670] hover:text-[#141413] ml-4 cursor-pointer"
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      {/* Main Content Sheet (max-w-1200px, generous vertical cadence) */}
      <main className="max-w-[1200px] w-full mx-auto px-6 py-8 flex-1 space-y-12">
        {screen === 'studio' && (
          <>
            <CinemaStageCard
              previewDataUrl={previewDataUrl}
              previewSize={previewSize}
              captionSummary={captionSummary}
              previewInFlight={previewInFlight}
              showRawVideo={showRawVideo}
              onToggleRaw={() => setShowRawVideo((v) => !v)}
              timestampSec={timestampSec}
              durationSec={durationSec}
              onTimestampChange={setTimestampSec}
              onRefreshPreview={() => triggerPreviewNow()}
              inputVideoPath={settings.input_video}
              onPickVideo={handlePickVideo}
              onTranscribeVideo={handleTranscribe}
              aspectRatio={settings.audio_aspect}
              motionCues={settings.motion_cues}
            />

            {/* 2-Column Studio Workbench */}
            <section className="grid grid-cols-1 lg:grid-cols-[440px_1fr] gap-6 items-start">
              <div className="space-y-5">
                <PresetStrip
                  presets={presets}
                  activePresetName={activePresetName}
                  settings={settings}
                  onApplyPreset={handleApplyPreset}
                  onOpenPresetFile={handleOpenPresetFile}
                  onSavePresetFile={handleSavePresetFile}
                  onResetWorkspace={handleResetWorkspace}
                  onToggleMultiPresetMode={(mode) => patchSettings({ multi_preset_mode: mode })}
                  onTogglePoolPreset={(name) => {
                    const exists = settings.multi_preset_pool.includes(name);
                    const nextPool = exists
                      ? settings.multi_preset_pool.filter((x) => x !== name)
                      : [...settings.multi_preset_pool, name];
                    patchSettings({ multi_preset_pool: nextPool });
                  }}
                />

                <ControlDeck
                  activeTab={activeTab}
                  onTabChange={setActiveTab}
                  settings={settings}
                  builtinFonts={builtinFonts}
                  playheadSec={timestampSec}
                  onSeekTo={setTimestampSec}
                  onPatchSettings={patchSettings}
                  onPickVideo={handlePickVideo}
                  onPickAudio={handlePickAudio}
                  onPickCustomFont={handlePickCustomFont}
                  onPickLut={handlePickLut}
                  onPickSfxFile={handlePickSfxFile}
                  onAnalyzeFaceTracking={handleAnalyzeFaceTracking}
                  geminiKeySaved={geminiKeySaved}
                  onSaveGeminiKey={async (key) => {
                    const saved = await saveGeminiApiKeyCmd(key);
                    setGeminiKeySaved(saved);
                    showNotice(false, saved ? 'Saved Google AI Studio API key locally.' : 'Cleared Gemini API key.');
                  }}
                />
              </div>

              <WordMatrixEditor
                rows={rows}
                selectedIndices={selectedIndices}
                canUndo={undoStack.length > 0}
                canRedo={redoStack.length > 0}
                onSelectRow={(idx, multi) => {
                  setSelectedIndices((prev) =>
                    multi
                      ? prev.includes(idx)
                        ? prev.filter((x) => x !== idx)
                        : [...prev, idx]
                      : [idx],
                  );
                }}
                onClearSelection={() => setSelectedIndices([])}
                onEditWordText={(idx, text) =>
                  pushHistoryAndSetRows((prev) =>
                    prev.map((r, i) => (i === idx ? { ...r, word: text } : r)),
                  )
                }
                onEditWordTime={(idx, start, end) =>
                  pushHistoryAndSetRows((prev) =>
                    prev.map((r, i) => (i === idx ? { ...r, start, end } : r)),
                  )
                }
                onEditWordOverride={(idx, patch) =>
                  pushHistoryAndSetRows((prev) =>
                    prev.map((r, i) => (i === idx ? { ...r, ...patch } : r)),
                  )
                }
                onAddWord={(text) =>
                  pushHistoryAndSetRows((prev) => {
                    const lastEnd = prev[prev.length - 1]?.end ?? 0;
                    return [
                      ...prev,
                      {
                        id: prev.length,
                        word: text,
                        start: Number(lastEnd.toFixed(2)),
                        end: Number((lastEnd + 0.45).toFixed(2)),
                        color: 'Default',
                        font: 'None',
                        x_nudge: 0,
                        y_nudge: 0,
                        rotoscope: 'Normal (Default)',
                      },
                    ];
                  })
                }
                onRemoveSelected={() => {
                  const selSet = new Set(selectedIndices);
                  pushHistoryAndSetRows((prev) =>
                    prev
                      .filter((_, i) => !selSet.has(i))
                      .map((r, i) => ({ ...r, id: i })),
                  );
                  setSelectedIndices([]);
                }}
                onResetSelectedOverrides={() => {
                  const selSet = new Set(selectedIndices);
                  pushHistoryAndSetRows((prev) =>
                    prev.map((r, i) =>
                      selSet.has(i)
                        ? {
                            ...r,
                            color: 'Default',
                            font: 'None',
                            x_nudge: 0,
                            y_nudge: 0,
                            rotoscope: 'Normal (Default)',
                          }
                        : r,
                    ),
                  );
                }}
                onReplaceAll={async (q, r) => {
                  if (!q.trim()) return;
                  const { words } = wordRowsToEnginePayload(rows);
                  const res = await replaceWordsCmd(words, q, r);
                  if (res.count === 0) {
                    showNotice(true, `No matches found for "${q}".`);
                    return;
                  }
                  pushHistoryAndSetRows((prev) =>
                    prev.map((row, idx) => ({
                      ...row,
                      word: res.words[idx]?.text ?? row.word,
                    })),
                  );
                  showNotice(false, `Replaced ${res.count} occurrence(s) of "${q}".`);
                }}
                onUndo={handleUndo}
                onRedo={handleRedo}
                onTranscribe={handleTranscribe}
                onSeekToWord={(sec) => setTimestampSec(sec)}
              />
            </section>
          </>
        )}

        {screen === 'prep' && (
          <PrepStudioView
            clips={prepClips}
            selectedClipId={selectedPrepId}
            selectedSegmentIdx={selectedPrepSegIdx}
            podcastMode={podcastMode}
            aggressionDb={aggressionDb}
            musicPath={bgmPath}
            musicVolume={bgmVolume}
            onAddClips={handleAddPrepClips}
            onSelectClip={(cid, segIdx) => {
              setSelectedPrepId(cid);
              setSelectedPrepSegIdx(segIdx);
            }}
            onRemoveClip={(cid) => {
              setPrepClips((prev) => prev.filter((c) => c.id !== cid));
              if (selectedPrepId === cid) setSelectedPrepId(null);
            }}
            onUpdateSegment={(cid, segIdx, s, e) => {
              setPrepClips((prev) =>
                prev.map((c) =>
                  c.id === cid
                    ? {
                        ...c,
                        segments: c.segments.map((seg, idx) =>
                          idx === segIdx ? [s, e] : seg,
                        ),
                      }
                    : c,
                ),
              );
            }}
            onSplitSegment={(cid, segIdx, splitAtSec) => {
              setPrepClips((prev) =>
                prev.map((c) => {
                  if (c.id !== cid) return c;
                  const target = c.segments[segIdx];
                  if (!target) return c;
                  const inBounds =
                    typeof splitAtSec === 'number' &&
                    splitAtSec > target[0] + 0.1 &&
                    splitAtSec < target[1] - 0.1;
                  const splitPoint = inBounds
                    ? Number(splitAtSec.toFixed(2))
                    : Number(((target[0] + target[1]) / 2).toFixed(2));
                  const nextSegs = [...c.segments];
                  nextSegs.splice(segIdx, 1, [target[0], splitPoint], [splitPoint, target[1]]);
                  return { ...c, segments: nextSegs };
                }),
              );
            }}
            onDeleteSegment={(cid, segIdx) => {
              setPrepClips((prev) =>
                prev.map((c) => {
                  if (c.id !== cid || c.segments.length <= 1) return c;
                  const nextSegs = c.segments.filter((_, idx) => idx !== segIdx);
                  setSelectedPrepSegIdx((cur) => Math.min(cur, Math.max(0, nextSegs.length - 1)));
                  return { ...c, segments: nextSegs };
                }),
              );
            }}
            onAutoCutSilences={handleAutoCutSilences}
            onTogglePodcastMode={setPodcastMode}
            onChangeAggressionDb={setAggressionDb}
            onPickMusic={async () => {
              const picked = await pickFilesDialog({
                title: 'Select Background Music',
                filters: [{ name: 'Audio Files', extensions: ['mp3', 'wav', 'm4a'] }],
              });
              if (picked.length > 0) setBgmPath(picked[0]);
            }}
            onClearMusic={() => setBgmPath(null)}
            onChangeMusicVolume={setBgmVolume}
            onCompileMaster={handleCompileMaster}
            onSkipToStudio={() => setScreen('studio')}
          />
        )}

        <CapabilitiesFooter
          outputDir={outputDir}
          whisperDir={whisperDir}
          mcpStatus={mcpStatus}
          onRegisterMcp={async () => {
            try {
              const status = await registerClaudeMcpCmd();
              setMcpStatus(status);
              showNotice(false, `Registered ZetaCap MCP server in ${status.config_path}`);
              return status;
            } catch (err) {
              showNotice(true, String(err));
              throw err;
            }
          }}
        />
      </main>
    </div>
  );
}

export default App;
