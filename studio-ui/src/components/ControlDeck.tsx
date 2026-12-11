import React, { useEffect, useState } from 'react';
import { Upload, Crosshair, Check, KeyRound, Download } from 'lucide-react';
import { MotionFxDeck } from './MotionFxDeck';
import {
  checkLocalWhisperStatusCmd,
  downloadLocalWhisperCmd,
  type LocalWhisperStatus,
} from '../lib/tauri';
import type { RenderSettings, SettingsTab } from '../types/studio';

interface ControlDeckProps {
  activeTab: SettingsTab;
  onTabChange: (tab: SettingsTab) => void;
  settings: RenderSettings;
  builtinFonts: string[];
  playheadSec: number;
  onSeekTo: (sec: number) => void;
  onPatchSettings: (patch: Partial<RenderSettings>) => void;
  onPickVideo: () => void;
  onPickAudio: () => void;
  onPickCustomFont: (isSecondary: boolean) => void;
  onPickLut: () => void;
  onPickSfxFile: () => void;
  onAnalyzeFaceTracking: () => void;
  geminiKeySaved: boolean;
  onSaveGeminiKey: (key: string) => Promise<void>;
}

const TABS: { id: SettingsTab; label: string }[] = [
  { id: 'media', label: 'Media' },
  { id: 'typography', label: 'Typography' },
  { id: '3d_color', label: '3D & Color' },
  { id: 'ai_fx', label: 'AI FX' },
  { id: 'audio_sfx', label: 'Audio SFX' },
  { id: 'motion_fx', label: 'Motion FX' },
];

export const ControlDeck: React.FC<ControlDeckProps> = ({
  activeTab,
  onTabChange,
  settings,
  builtinFonts,
  playheadSec,
  onSeekTo,
  onPatchSettings,
  onPickVideo,
  onPickAudio,
  onPickCustomFont,
  onPickLut,
  onPickSfxFile,
  onAnalyzeFaceTracking,
  geminiKeySaved,
  onSaveGeminiKey,
}) => {
  const [geminiKeyDraft, setGeminiKeyDraft] = useState('');
  const [savingKey, setSavingKey] = useState(false);
  const [whisperStatus, setWhisperStatus] = useState<LocalWhisperStatus | null>(null);
  const [downloadingWhisper, setDownloadingWhisper] = useState(false);
  const [whisperDownloadError, setWhisperDownloadError] = useState<string | null>(null);

  useEffect(() => {
    if (settings.transcription_backend !== 'local_whisper') return;
    let cancelled = false;
    checkLocalWhisperStatusCmd(settings.accuracy_level)
      .then((st) => {
        if (!cancelled) {
          setWhisperStatus(st);
          setWhisperDownloadError(null);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [settings.transcription_backend, settings.accuracy_level]);
  return (
    <div className="rounded-[16px] bg-[#FFFFFF] border border-[#E5E4DF] overflow-hidden">
      {/* Hairline Tab Bar */}
      <div className="px-3 pt-3 pb-2.5 border-b border-[#EFECE6] flex flex-wrap gap-1">
        {TABS.map((t) => {
          const active = activeTab === t.id;
          return (
            <button
              key={t.id}
              type="button"
              onClick={() => onTabChange(t.id)}
              className={`px-3 py-1 rounded-full text-[11.5px] font-medium transition-colors cursor-pointer ${
                active
                  ? 'bg-[#141413] text-[#FBFBF9]'
                  : 'text-[#787670] hover:text-[#141413] hover:bg-[#F2EFE9]'
              }`}
            >
              {t.label}
            </button>
          );
        })}
      </div>

      {/* Tab Body */}
      <div className="p-4 max-h-[540px] overflow-y-auto divide-y divide-[#EFECE6]">
        {activeTab === 'media' && (
          <>
            <RowItem label="Input Video Source" sub="MP4, MOV, MKV (single or batch)">
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onPickVideo}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#F2EFE9] border border-[#E5E4DF] text-[11.5px] font-medium text-[#141413] hover:bg-[#E5DFC5] cursor-pointer"
                >
                  <Upload className="w-3 h-3" />
                  <span>Browse</span>
                </button>
                {settings.input_video && (
                  <button
                    type="button"
                    onClick={() => onPatchSettings({ input_video: null })}
                    className="text-[11px] text-[#787670] hover:text-[#141413] cursor-pointer"
                  >
                    Clear
                  </button>
                )}
              </div>
              {settings.input_video && (
                <p className="font-mono-tech text-[10px] text-[#787670] mt-1.5 truncate">
                  {settings.input_video}
                </p>
              )}
            </RowItem>

            <RowItem label="Standalone Audio" sub="Used if generating audio-only reel">
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onPickAudio}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#F2EFE9] border border-[#E5E4DF] text-[11.5px] font-medium text-[#141413] hover:bg-[#E5DFC5] cursor-pointer"
                >
                  <Upload className="w-3 h-3" />
                  <span>Browse Audio</span>
                </button>
                {settings.input_audio && (
                  <button
                    type="button"
                    onClick={() => onPatchSettings({ input_audio: null })}
                    className="text-[11px] text-[#787670] hover:text-[#141413] cursor-pointer"
                  >
                    Clear
                  </button>
                )}
              </div>
            </RowItem>

            <RowItem label="Canvas Aspect Ratio">
              <SelectField
                value={settings.audio_aspect}
                options={[
                  '9:16 (TikTok/Reels)',
                  '16:9 (YouTube)',
                  '1:1 (Square)',
                ]}
                onChange={(val) => onPatchSettings({ audio_aspect: val })}
              />
            </RowItem>

            <RowItem label="Transcription Engine" sub="Offline Whisper or 93-language Gemini">
              <SelectField
                value={settings.transcription_backend}
                options={[
                  'Local Whisper (Offline)',
                  'Gemini Transcribe 1 (BYOK · 93 Languages)',
                ]}
                onChange={(val) => onPatchSettings({ transcription_backend: val })}
              />
            </RowItem>

            {settings.transcription_backend.toLowerCase().includes('gemini') ? (
              <>
                <RowItem
                  label="Google AI Studio API Key"
                  sub={geminiKeySaved ? '✓ Key saved locally' : 'Free tier: 30 RPM · 100K TPM'}
                >
                  <div className="flex items-center gap-2">
                    <div className="relative flex-1">
                      <KeyRound className="w-3 h-3 text-[#787670] absolute left-2.5 top-2 pointer-events-none" />
                      <input
                        type="password"
                        placeholder={geminiKeySaved ? '•••••••• (saved — paste to replace)' : 'Paste AIza... key'}
                        value={geminiKeyDraft}
                        onChange={(e) => setGeminiKeyDraft(e.target.value)}
                        className="w-full pl-7 pr-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11.5px] outline-none focus:border-[#141413]"
                      />
                    </div>
                    <button
                      type="button"
                      disabled={savingKey || !geminiKeyDraft.trim()}
                      onClick={async () => {
                        setSavingKey(true);
                        try {
                          await onSaveGeminiKey(geminiKeyDraft);
                          setGeminiKeyDraft('');
                        } finally {
                          setSavingKey(false);
                        }
                      }}
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[#E5DFC5] text-[#181816] text-[11px] font-medium disabled:opacity-40 cursor-pointer"
                    >
                      <Check className="w-3 h-3" />
                      <span>{savingKey ? 'Saving...' : 'Save Key'}</span>
                    </button>
                  </div>
                </RowItem>

                <RowItem label="Custom Vocabulary (Optional)" sub="Comma-separated brands or terms">
                  <input
                    type="text"
                    placeholder="ZetaCap, Hormozi, NVENC..."
                    value={settings.custom_vocabulary.join(', ')}
                    onChange={(e) =>
                      onPatchSettings({
                        custom_vocabulary: e.target.value
                          .split(',')
                          .map((s) => s.trim())
                          .filter(Boolean),
                      })
                    }
                    className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px] outline-none focus:border-[#141413]"
                  />
                </RowItem>
              </>
            ) : (
              <>
                <RowItem label="Whisper Accuracy Model">
                  <SelectField
                    value={settings.accuracy_level}
                    options={[
                      'Fast (Default)',
                      'High Accuracy (Requires Background Download)',
                    ]}
                    onChange={(val) => onPatchSettings({ accuracy_level: val })}
                  />
                </RowItem>

                <RowItem
                  label="Offline Runtime & Model"
                  sub={
                    whisperStatus?.ready
                      ? `✓ Ready (${whisperStatus.model_size}${whisperStatus.has_python_fallback && !whisperStatus.has_model ? ' via Python' : ''})`
                      : `Not downloaded (${whisperStatus?.model_size ?? (settings.accuracy_level.toLowerCase().includes('fast') ? 'tiny' : 'small')})`
                  }
                >
                  <div className="flex flex-col items-end gap-1">
                    <button
                      type="button"
                      disabled={downloadingWhisper || Boolean(whisperStatus?.ready)}
                      onClick={async () => {
                        setDownloadingWhisper(true);
                        setWhisperDownloadError(null);
                        try {
                          const st = await downloadLocalWhisperCmd(settings.accuracy_level);
                          setWhisperStatus(st);
                        } catch (err) {
                          setWhisperDownloadError(String(err));
                        } finally {
                          setDownloadingWhisper(false);
                        }
                      }}
                      className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#E5DFC5] text-[#181816] text-[11px] font-medium hover:bg-[#DCD4B4] disabled:opacity-50 cursor-pointer"
                    >
                      <Download className="w-3 h-3" />
                      <span>
                        {downloadingWhisper
                          ? 'Downloading...'
                          : whisperStatus?.ready
                            ? 'Installed'
                            : 'Download Local Whisper'}
                      </span>
                    </button>
                    {whisperDownloadError && (
                      <span className="text-[10.5px] text-red-600 text-right max-w-[230px]">
                        {whisperDownloadError}
                      </span>
                    )}
                  </div>
                </RowItem>
              </>
            )}

            <RowItem label="Export Destination Mode">
              <SelectField
                value={settings.output_mode_dropdown}
                options={[
                  'Burn directly into original video',
                  'Green Screen Matte (Only Captions on #00FF00)',
                  'Export as Transparent MOV (Captions Only)',
                ]}
                onChange={(val) => onPatchSettings({ output_mode_dropdown: val })}
              />
            </RowItem>
          </>
        )}

        {activeTab === 'typography' && (
          <>
            <RowItem
              label="Primary Font Family"
              sub="English & non-English Unicode (Malayalam, Hindi, Arabic) + custom .TTF/.OTF/.TTC"
            >
              <div className="flex items-center gap-2">
                <SelectField
                  value={settings.font_preset_dropdown}
                  options={
                    builtinFonts.includes(settings.font_preset_dropdown)
                      ? builtinFonts
                      : [...builtinFonts, settings.font_preset_dropdown]
                  }
                  onChange={(val) =>
                    onPatchSettings({ font_preset_dropdown: val, font_upload: null })
                  }
                />
                <button
                  type="button"
                  onClick={() => onPickCustomFont(false)}
                  title="Add custom or non-English .ttf / .otf / .ttc font"
                  className="px-2.5 py-1 rounded-[6px] bg-[#F2EFE9] hover:bg-[#EAE6DF] border border-[#E5E4DF] text-[11px] font-medium whitespace-nowrap cursor-pointer"
                >
                  + Add Font
                </button>
              </div>
            </RowItem>

            <RowItem label="Multi-Font Alternation">
              <SelectField
                value={settings.multi_font_mode}
                options={[
                  'Single Primary Font',
                  'Dual Fonts (Alternating)',
                  'Dual Fonts (Random)',
                  'Chunk-Wise Alternation',
                  'Line-Wise Contrast',
                ]}
                onChange={(val) => onPatchSettings({ multi_font_mode: val })}
              />
            </RowItem>

            {settings.multi_font_mode !== 'Single Primary Font' && (
              <RowItem label="Secondary Font Family">
                <div className="flex items-center gap-2">
                  <SelectField
                    value={settings.font_preset_choice_2}
                    options={(() => {
                      const base = ['Same as Primary Font (Single Font Mode)', ...builtinFonts];
                      const unique = Array.from(new Set(base));
                      return unique.includes(settings.font_preset_choice_2)
                        ? unique
                        : [...unique, settings.font_preset_choice_2];
                    })()}
                    onChange={(val) =>
                      onPatchSettings({ font_preset_choice_2: val, font_file_2: null })
                    }
                  />
                  <button
                    type="button"
                    onClick={() => onPickCustomFont(true)}
                    title="Add custom or non-English secondary .ttf / .otf / .ttc font"
                    className="px-2.5 py-1 rounded-[6px] bg-[#F2EFE9] hover:bg-[#EAE6DF] border border-[#E5E4DF] text-[11px] font-medium whitespace-nowrap cursor-pointer"
                  >
                    + Add Font
                  </button>
                </div>
              </RowItem>
            )}

            <SliderRow
              label="Top Line Font Size"
              value={settings.font_size_slider}
              min={36}
              max={240}
              step={1}
              unit="px"
              onChange={(v) => onPatchSettings({ font_size_slider: v })}
            />

            <SliderRow
              label="Bottom Line Font Size"
              value={settings.bottom_font_size_slider}
              min={36}
              max={240}
              step={1}
              unit="px"
              onChange={(v) => onPatchSettings({ bottom_font_size_slider: v })}
            />

            <SliderRow
              label="Max Words / Chunk"
              value={settings.max_words_slider}
              min={1}
              max={6}
              step={1}
              onChange={(v) => onPatchSettings({ max_words_slider: v })}
            />

            <SliderRow
              label="Max Characters / Line"
              value={settings.max_chars_slider}
              min={10}
              max={48}
              step={1}
              onChange={(v) => onPatchSettings({ max_chars_slider: v })}
            />

            <RowItem label="Line Stacking">
              <SelectField
                value={settings.lines_mode_dropdown}
                options={['Auto (Wrap if needed)', 'Single Line Forced', 'Two Lines Forced']}
                onChange={(val) => onPatchSettings({ lines_mode_dropdown: val })}
              />
            </RowItem>

            <SliderRow
              label="Line Vertical Spacing"
              value={settings.line_spacing_scale}
              min={0.5}
              max={1.6}
              step={0.02}
              onChange={(v) => onPatchSettings({ line_spacing_scale: v })}
            />

            <RowItem label="Vertical Anchor">
              <SelectField
                value={settings.vertical_alignment}
                options={['Center', 'Bottom', 'Top', 'Upper Third', 'Bottom-Third', 'Bottom Edge']}
                onChange={(val) => onPatchSettings({ vertical_alignment: val })}
              />
            </RowItem>

            <RowItem label="Kinetic Animation">
              <SelectField
                value={settings.text_animation_style}
                options={['Classic Wipe (Default)', 'Fade-in Blur', 'Slide']}
                onChange={(val) => onPatchSettings({ text_animation_style: val })}
              />
            </RowItem>

            <SliderRow
              label="Global Position X"
              value={settings.pos_offset_x}
              min={-400}
              max={400}
              step={2}
              unit="px"
              onChange={(v) => onPatchSettings({ pos_offset_x: v })}
            />

            <SliderRow
              label="Global Position Y"
              value={settings.pos_offset_y}
              min={-600}
              max={600}
              step={2}
              unit="px"
              onChange={(v) => onPatchSettings({ pos_offset_y: v })}
            />

            <ToggleRow
              label="Random Brush Highlights"
              checked={settings.random_brush_highlights}
              onChange={(v) => onPatchSettings({ random_brush_highlights: v })}
            />
          </>
        )}

        {activeTab === '3d_color' && (
          <>
            <RowItem label="3D Specular Sheen Scope">
              <SelectField
                value={settings.sheen_3d_scope}
                options={[
                  'Both Lines (Top + Bottom - Default)',
                  'Top Line Only (Upper Line)',
                  'Bottom Line Only (Lower Line)',
                  'Disabled (Flat 2D Typography)',
                ]}
                onChange={(val) => onPatchSettings({ sheen_3d_scope: val })}
              />
            </RowItem>

            <SliderRow
              label="Specular Gloss Intensity"
              value={settings.gloss_intensity}
              min={0}
              max={2.5}
              step={0.05}
              onChange={(v) => onPatchSettings({ gloss_intensity: v })}
            />

            <RowItem label="Line 1 Vertical Gradient" sub="Top · Mid · Bottom · Extrusion">
              <div className="flex items-center gap-2">
                <ColorPill label="Top" value={settings.t1_top} onChange={(v) => onPatchSettings({ t1_top: v })} />
                <ColorPill label="Mid" value={settings.t1_mid} onChange={(v) => onPatchSettings({ t1_mid: v })} />
                <ColorPill label="Bot" value={settings.t1_bot} onChange={(v) => onPatchSettings({ t1_bot: v })} />
                <ColorPill label="Shd" value={settings.t1_shadow} onChange={(v) => onPatchSettings({ t1_shadow: v })} />
              </div>
            </RowItem>

            <RowItem label="Line 2 Vertical Gradient" sub="Top · Mid · Bottom · Extrusion">
              <div className="flex items-center gap-2">
                <ColorPill label="Top" value={settings.t2_top} onChange={(v) => onPatchSettings({ t2_top: v })} />
                <ColorPill label="Mid" value={settings.t2_mid} onChange={(v) => onPatchSettings({ t2_mid: v })} />
                <ColorPill label="Bot" value={settings.t2_bot} onChange={(v) => onPatchSettings({ t2_bot: v })} />
                <ColorPill label="Shd" value={settings.t2_shadow} onChange={(v) => onPatchSettings({ t2_shadow: v })} />
              </div>
            </RowItem>

            <ToggleRow
              label="3D Extruded Block Shadow"
              checked={settings.show_shadow}
              onChange={(v) => onPatchSettings({ show_shadow: v })}
            />

            {settings.show_shadow && (
              <SliderRow
                label="Shadow Extrusion Depth"
                value={settings.shadow_depth}
                min={1}
                max={12}
                step={1}
                unit="px"
                onChange={(v) => onPatchSettings({ shadow_depth: v })}
              />
            )}

            <ToggleRow
              label="Atmospheric Glow Halo"
              checked={settings.show_glow}
              onChange={(v) => onPatchSettings({ show_glow: v })}
            />

            {settings.show_glow && (
              <>
                <SliderRow
                  label="Glow Strength"
                  value={settings.glow_strength}
                  min={0.1}
                  max={2.5}
                  step={0.05}
                  onChange={(v) => onPatchSettings({ glow_strength: v })}
                />
                <RowItem label="Glow Tint Colors">
                  <div className="flex items-center gap-3">
                    <ColorPill label="Line 1" value={settings.t1_glow} onChange={(v) => onPatchSettings({ t1_glow: v })} />
                    <ColorPill label="Line 2" value={settings.t2_glow} onChange={(v) => onPatchSettings({ t2_glow: v })} />
                  </div>
                </RowItem>
              </>
            )}

            <ToggleRow
              label="Caption Backing Box"
              checked={settings.bg_box_enable}
              onChange={(v) => onPatchSettings({ bg_box_enable: v })}
            />

            <RowItem label="3D LUT Color Grading">
              <div className="flex items-center gap-2">
                <SelectField
                  value={settings.color_grade_style}
                  options={[
                    'None',
                    'Auto-Correct',
                    'Cinematic Teal & Orange',
                    'Vibrant Pop',
                    'Moody B&W',
                    'Custom Upload (.cube)',
                  ]}
                  onChange={(val) => onPatchSettings({ color_grade_style: val })}
                />
                {settings.color_grade_style === 'Custom Upload (.cube)' && (
                  <button
                    type="button"
                    onClick={onPickLut}
                    className="px-2.5 py-1 rounded-[6px] bg-[#F2EFE9] border border-[#E5E4DF] text-[11px] font-medium cursor-pointer"
                  >
                    .CUBE
                  </button>
                )}
              </div>
            </RowItem>
          </>
        )}

        {activeTab === 'ai_fx' && (
          <>
            <ToggleRow
              label="AI Face Auto-Zoom Cadence"
              checked={settings.enable_auto_zoom}
              onChange={(v) => onPatchSettings({ enable_auto_zoom: v })}
            />

            <div className="py-3 flex items-center justify-between">
              <div>
                <div className="text-[12px] font-medium text-[#141413]">Face Keyframe Pre-Scan</div>
                <div className="text-[11px] text-[#787670]">YuNet ONNX + Quintic S-Curve</div>
              </div>
              <button
                type="button"
                onClick={onAnalyzeFaceTracking}
                className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[#E5DFC5] text-[#181816] text-[11px] font-medium hover:bg-[#DCD4B4] cursor-pointer"
              >
                <Crosshair className="w-3 h-3" />
                <span>Run Tracker</span>
              </button>
            </div>

            <SliderRow
              label="Zoom Punch Scale"
              value={settings.zoom_factor}
              min={1.05}
              max={1.6}
              step={0.01}
              unit="×"
              onChange={(v) => onPatchSettings({ zoom_factor: v })}
            />

            <RowItem label="Zoom Transition Curve">
              <SelectField
                value={settings.zoom_transition_style}
                options={[
                  '🌊 Lush S-Curve Cinematic Glide',
                  '⚡ Fast Snappy CapCut Punch',
                ]}
                onChange={(val) => onPatchSettings({ zoom_transition_style: val })}
              />
            </RowItem>

            <ToggleRow
              label="Continuous Dynamic Tracking"
              checked={settings.enable_dynamic_tracking}
              onChange={(v) => onPatchSettings({ enable_dynamic_tracking: v })}
            />

            <RowItem label="Tracking Mode">
              <SelectField
                value={settings.tracking_mode}
                options={[
                  'Auto-Zoom to Fill Voids (Method B)',
                  'Edge Clamping (Method A)',
                  'Cinematic Fluid Gimbal (Pro Steadicam)',
                  'Dynamic Punch & Reframe',
                ]}
                onChange={(val) => onPatchSettings({ tracking_mode: val })}
              />
            </RowItem>

            {settings.enable_dynamic_tracking && (
              <>
                <SliderRow
                  label="Tracking Smoothness"
                  value={settings.tracking_smoothness}
                  min={1}
                  max={30}
                  step={1}
                  unit="fr"
                  onChange={(v) => onPatchSettings({ tracking_smoothness: v })}
                />
                <SliderRow
                  label="Track Start (0 = Full)"
                  value={settings.tracking_start_sec}
                  min={0}
                  max={60}
                  step={0.5}
                  unit="s"
                  onChange={(v) => onPatchSettings({ tracking_start_sec: v })}
                />
                <SliderRow
                  label="Track End (0 = Full)"
                  value={settings.tracking_end_sec}
                  min={0}
                  max={60}
                  step={0.5}
                  unit="s"
                  onChange={(v) => onPatchSettings({ tracking_end_sec: v })}
                />
              </>
            )}

            <ToggleRow
              label="Rotoscope Text Behind Speaker"
              checked={settings.rotoscope_enable}
              onChange={(v) => onPatchSettings({ rotoscope_enable: v })}
            />

            {settings.rotoscope_enable && (
              <>
                <RowItem label="Custom Rotoscope Word">
                  <input
                    type="text"
                    value={settings.custom_roto_text}
                    onChange={(e) => onPatchSettings({ custom_roto_text: e.target.value })}
                    className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px] text-[#141413] outline-none"
                  />
                </RowItem>
                <RowItem label="Downsample Speed">
                  <SelectField
                    value={settings.rotoscope_downsample}
                    options={[
                      '0.50 (Medium)',
                      '0.25 (Fastest / Recommended - 60 FPS)',
                      '0.125 (Ultra Fast)',
                    ]}
                    onChange={(val) => onPatchSettings({ rotoscope_downsample: val })}
                  />
                </RowItem>
              </>
            )}
          </>
        )}

        {activeTab === 'audio_sfx' && (
          <>
            <ToggleRow
              label="Enable Pop-Up Caption SFX"
              checked={settings.enable_sfx}
              onChange={(v) => onPatchSettings({ enable_sfx: v })}
            />

            <RowItem label="Sound Effect Preset">
              <div className="flex items-center gap-2">
                <SelectField
                  value={settings.sfx_preset_dropdown}
                  options={[
                    'Mixkit Modern Technology Select (Default - 0.5s Clean Click)',
                    'Motion Design AfterEffects Pop (0.4s Punchy Pop)',
                    'UI Caption Accent (Subtle Soft Bubble Pop)',
                  ]}
                  onChange={(val) => onPatchSettings({ sfx_preset_dropdown: val })}
                />
                <button
                  type="button"
                  onClick={onPickSfxFile}
                  className="px-2.5 py-1 rounded-[6px] bg-[#F2EFE9] border border-[#E5E4DF] text-[11px] font-medium cursor-pointer"
                >
                  .WAV
                </button>
              </div>
            </RowItem>

            <RowItem label="Trigger Cadence">
              <SelectField
                value={settings.sfx_trigger_mode}
                options={[
                  'Every New Caption Chunk (Every 2-4 Words)',
                  'Every 2nd Chunk (More Reserved / Occasional)',
                  'Every Single Word Pop-Up (High Energy / Fast Paced)',
                ]}
                onChange={(val) => onPatchSettings({ sfx_trigger_mode: val })}
              />
            </RowItem>

            <SliderRow
              label="SFX Mix Volume"
              value={settings.sfx_volume_slider}
              min={0.05}
              max={1.0}
              step={0.05}
              onChange={(v) => onPatchSettings({ sfx_volume_slider: v })}
            />

            <SliderRow
              label="Minimum Cooldown"
              value={settings.sfx_cooldown_slider}
              min={0.1}
              max={1.5}
              step={0.05}
              unit="s"
              onChange={(v) => onPatchSettings({ sfx_cooldown_slider: v })}
            />
          </>
        )}

        {activeTab === 'motion_fx' && (
          <MotionFxDeck
            cues={settings.motion_cues}
            playheadSec={playheadSec}
            onChangeCues={(cues) => onPatchSettings({ motion_cues: cues })}
            onSeekTo={onSeekTo}
          />
        )}
      </div>
    </div>
  );
};

/* --- Minimalist Sub-Controls --- */

const RowItem: React.FC<{ label: string; sub?: string; children: React.ReactNode }> = ({
  label,
  sub,
  children,
}) => (
  <div className="py-3 first:pt-1 last:pb-1 space-y-1.5">
    <div className="flex items-baseline justify-between gap-2">
      <span className="text-[12px] font-medium text-[#141413]">{label}</span>
      {sub && <span className="text-[10.5px] text-[#787670]">{sub}</span>}
    </div>
    <div>{children}</div>
  </div>
);

const SelectField: React.FC<{
  value: string;
  options: string[];
  onChange: (val: string) => void;
}> = ({ value, options, onChange }) => (
  <select
    value={value}
    onChange={(e) => onChange(e.target.value)}
    className="w-full px-2.5 py-1.5 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px] text-[#141413] outline-none focus:border-[#141413]"
  >
    {!options.includes(value) && <option value={value}>{value}</option>}
    {options.map((opt) => (
      <option key={opt} value={opt}>
        {opt}
      </option>
    ))}
  </select>
);

const SliderRow: React.FC<{
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  unit?: string;
  onChange: (v: number) => void;
}> = ({ label, value, min, max, step, unit = '', onChange }) => (
  <div className="py-2.5 flex items-center justify-between gap-4">
    <span className="text-[12px] font-medium text-[#141413] shrink-0">{label}</span>
    <div className="flex items-center gap-3 flex-1 max-w-[230px]">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(e) => onChange(parseFloat(e.target.value))}
        className="werk-slider w-full"
      />
      <span className="font-mono-tech text-[11px] text-[#787670] tabular-nums w-14 whitespace-nowrap shrink-0 text-right">
        {Number.isInteger(step) ? value : value.toFixed(2)}
        {unit}
      </span>
    </div>
  </div>
);

const ToggleRow: React.FC<{
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}> = ({ label, checked, onChange }) => (
  <div className="py-3 flex items-center justify-between gap-2">
    <span className="text-[12px] font-medium text-[#141413]">{label}</span>
    <button
      type="button"
      onClick={() => onChange(!checked)}
      className={`w-9 h-5 rounded-full transition-colors p-0.5 cursor-pointer flex items-center ${
        checked ? 'bg-[#141413] justify-end' : 'bg-[#E5E4DF] justify-start'
      }`}
    >
      <span className="w-4 h-4 rounded-full bg-[#FFFFFF] shadow-sm" />
    </button>
  </div>
);

const ColorPill: React.FC<{
  label: string;
  value: string;
  onChange: (hex: string) => void;
}> = ({ label, value, onChange }) => (
  <label className="inline-flex items-center gap-1.5 px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] cursor-pointer hover:border-[#141413]/40">
    <input
      type="color"
      value={value}
      onChange={(e) => onChange(e.target.value.toUpperCase())}
      className="w-3.5 h-3.5 rounded-full border-0 p-0 bg-transparent cursor-pointer"
    />
    <span className="font-mono-tech text-[10px] text-[#787670]">{label}</span>
  </label>
);
