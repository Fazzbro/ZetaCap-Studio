import type { MotionCueSpec } from '../motion/MotionOverlayRenderer';

export type ScreenMode = 'studio' | 'prep';

export type SettingsTab = 'media' | 'typography' | '3d_color' | 'ai_fx' | 'audio_sfx' | 'motion_fx';

export type MotionCue = MotionCueSpec;

export interface PresetInfo {
  name: string;
  path: string;
  format: 'Zeta' | 'Json' | string;
}

export interface WordTimestamp {
  index: number;
  text: string;
  start: number;
  end: number;
  confidence?: number | null;
}

export interface WordRow {
  id: number;
  word: string;
  start: number;
  end: number;
  color: string;
  font: string;
  x_nudge: number;
  y_nudge: number;
  rotoscope: string;
}

export interface WordOverride {
  word_index: number;
  text_override?: string | null;
  font_override?: string | null;
  color_override?: string | null;
  x_nudge: number;
  y_nudge: number;
  rotoscope_override: string;
}

export interface AudioSegment {
  start: number;
  end: number;
}

export interface ZoomKeyframe {
  time: number;
  end_time?: number | null;
  scale: number;
  center_x: number;
  center_y: number;
  angle_deg?: number;
  is_zoomed: boolean;
  easing: string;
}

export interface PrepClip {
  id: string;
  path: string;
  filename: string;
  durationSec: number;
  width?: number;
  height?: number;
  segments: [number, number][];
}

export interface RenderSettings {
  input_video: string | null;
  input_audio: string | null;
  audio_aspect: string;
  accuracy_level: string;
  output_mode_dropdown: string;

  font_preset_dropdown: string;
  font_upload: string | null;
  multi_font_mode: string;
  font_preset_choice_2: string;
  font_file_2: string | null;
  font_size_slider: number;
  bottom_font_size_slider: number;

  max_words_slider: number;
  max_chars_slider: number;
  lines_mode_dropdown: string;
  line_spacing_scale: number;
  vertical_alignment: string;
  text_animation_style: string;
  pos_offset_x: number;
  pos_offset_y: number;
  random_brush_highlights: boolean;

  show_shadow: boolean;
  shadow_depth: number;
  shadow_step_x: number;
  shadow_step_y: number;
  sheen_3d_scope: string;
  gloss_intensity: number;
  t1_top: string;
  t1_mid: string;
  t1_bot: string;
  t1_shadow: string;
  t2_top: string;
  t2_mid: string;
  t2_bot: string;
  t2_shadow: string;
  show_glow: boolean;
  t1_glow: string;
  t2_glow: string;
  glow_strength: number;
  bg_box_enable: boolean;
  bg_box_color: string;

  color_grade_style: string;
  custom_lut_path: string | null;

  enable_auto_zoom: boolean;
  zoom_factor: number;
  zoom_frequency: number;
  zoom_transition_style: string;
  face_detector_model: string;
  min_cooldown_slider: number;
  zoom_hold_slider: number;
  enable_dynamic_tracking: boolean;
  tracking_mode: string;
  tracking_smoothness: number;
  tracking_start_sec: number;
  tracking_end_sec: number;

  enable_sfx: boolean;
  sfx_preset_dropdown: string;
  sfx_upload_file: string | null;
  sfx_volume_slider: number;
  sfx_trigger_mode: string;
  sfx_cooldown_slider: number;

  rotoscope_enable: boolean;
  enable_3d_parallax: boolean;
  rotoscope_style: string;
  rotoscope_outline_width: number;
  custom_roto_text: string;
  custom_roto_font: string;
  custom_roto_font_file: string | null;
  custom_roto_font_size: number;
  custom_roto_color: string;
  custom_roto_show_glow: boolean;
  custom_roto_glow_color: string;
  custom_roto_glow_strength: number;
  custom_roto_pos_x: number;
  custom_roto_pos_y: number;
  rotoscope_start_sec: number;
  rotoscope_end_sec: number;
  rotoscope_downsample: string;

  multi_preset_mode: string;
  multi_preset_pool: string[];
  multi_preset_lock_alignment: boolean;
  multi_preset_unified_zoom: boolean;

  motion_cues: MotionCue[];

  transcription_backend: string;
  custom_vocabulary: string[];
}

export interface InitialStateDto {
  default_settings: RenderSettings;
  presets: PresetInfo[];
  builtin_fonts: string[];
  output_dir: string;
  presets_dir: string;
  whisper_dir: string;
}

export interface PreviewResponseDto {
  image_data_url: string;
  width: number;
  height: number;
  caption_summary: string;
  video_duration_sec: number | null;
}

export interface ProbeVideoDto {
  duration_sec: number;
  width: number;
  height: number;
  fps: number;
}

export interface ProgressEventPayload {
  job: string;
  fraction: number;
  message: string;
}

export const DEFAULT_RENDER_SETTINGS: RenderSettings = {
  input_video: null,
  input_audio: null,
  audio_aspect: '9:16 (TikTok/Reels)',
  accuracy_level: 'Fast (Default)',
  output_mode_dropdown: 'Burn directly into original video',

  font_preset_dropdown: 'Poppins Bold',
  font_upload: null,
  multi_font_mode: 'Single Primary Font',
  font_preset_choice_2: 'Poppins Bold',
  font_file_2: null,
  font_size_slider: 145,
  bottom_font_size_slider: 145,

  max_words_slider: 2,
  max_chars_slider: 28,
  lines_mode_dropdown: 'Auto (Wrap if needed)',
  line_spacing_scale: 0.82,
  vertical_alignment: 'Center',
  text_animation_style: 'Classic Wipe (Default)',
  pos_offset_x: 0,
  pos_offset_y: 0,
  random_brush_highlights: false,

  show_shadow: true,
  shadow_depth: 3,
  shadow_step_x: 1,
  shadow_step_y: 1,
  sheen_3d_scope: 'Both Lines (Top + Bottom - Default)',
  gloss_intensity: 0.7,
  t1_top: '#FFBD59',
  t1_mid: '#FF7300',
  t1_bot: '#E53900',
  t1_shadow: '#3D1400',
  t2_top: '#FFFFFF',
  t2_mid: '#FFFFFF',
  t2_bot: '#E2E8F0',
  t2_shadow: '#222225',
  show_glow: true,
  t1_glow: '#FF7300',
  t2_glow: '#222225',
  glow_strength: 1.0,
  bg_box_enable: false,
  bg_box_color: '#F5F2DA',

  color_grade_style: 'None',
  custom_lut_path: null,

  enable_auto_zoom: false,
  zoom_factor: 1.18,
  zoom_frequency: 3,
  zoom_transition_style: '🌊 Lush S-Curve Cinematic Glide',
  face_detector_model: 'YuNet Deep Neural Network',
  min_cooldown_slider: 6.0,
  zoom_hold_slider: 4.0,
  enable_dynamic_tracking: false,
  tracking_mode: 'Auto-Zoom to Fill Voids (Method B)',
  tracking_smoothness: 15,
  tracking_start_sec: 0.0,
  tracking_end_sec: 0.0,

  enable_sfx: true,
  sfx_preset_dropdown: 'Mixkit Modern Technology Select (Default - 0.5s Clean Click)',
  sfx_upload_file: null,
  sfx_volume_slider: 0.3,
  sfx_trigger_mode: 'Every New Caption Chunk (Every 2-4 Words)',
  sfx_cooldown_slider: 0.35,

  rotoscope_enable: false,
  enable_3d_parallax: false,
  rotoscope_style: 'Text Behind Speaker (Standard Full Rotoscope - Default)',
  rotoscope_outline_width: 3,
  custom_roto_text: 'CUSTOM TEXT',
  custom_roto_font: 'Poppins Bold',
  custom_roto_font_file: null,
  custom_roto_font_size: 150,
  custom_roto_color: '#FFFFFF',
  custom_roto_show_glow: false,
  custom_roto_glow_color: '#FF7300',
  custom_roto_glow_strength: 1.0,
  custom_roto_pos_x: 0,
  custom_roto_pos_y: 0,
  rotoscope_start_sec: 0.0,
  rotoscope_end_sec: 5.0,
  rotoscope_downsample: '0.25 (Fastest / Recommended - 60 FPS)',

  multi_preset_mode: 'Single Preset (Disabled)',
  multi_preset_pool: [],
  multi_preset_lock_alignment: true,
  multi_preset_unified_zoom: true,

  motion_cues: [],

  transcription_backend: 'Local Whisper (Offline)',
  custom_vocabulary: [],
};

export const BUILTIN_PRESET_NAMES = [
  'clean white',
  'green glow',
  'liquid glass',
  'mix portrait',
  'white in red',
];

export const ROTO_MODES = [
  'Normal (Default)',
  'Text Behind Speaker (Masked - Layer 2)',
  'Text In Front of Speaker (Unmasked - Layer 4)',
  'Outline Over Subject (Masking Effect)',
  '[DELETED] (Remove Word from Video)',
];

export function formatTimecode(sec: number): string {
  const safe = Math.max(0, Number.isFinite(sec) ? sec : 0);
  const mins = Math.floor(safe / 60);
  const rem = safe - mins * 60;
  return `${String(mins).padStart(2, '0')}:${rem.toFixed(2).padStart(5, '0')}`;
}

export function wordRowsToEnginePayload(rows: WordRow[]): {
  words: WordTimestamp[];
  overrides: WordOverride[];
} {
  const words: WordTimestamp[] = rows.map((r, idx) => ({
    index: idx,
    text: r.word,
    start: r.start,
    end: r.end,
    confidence: null,
  }));
  const overrides: WordOverride[] = [];
  rows.forEach((r, idx) => {
    const hasColor =
      r.color.trim().length > 0 &&
      r.color.trim().toLowerCase() !== 'default' &&
      r.color.trim().toLowerCase() !== 'none';
    const hasFont =
      r.font.trim().length > 0 &&
      r.font.trim().toLowerCase() !== 'none' &&
      r.font.trim().toLowerCase() !== 'default';
    const hasNudge = Math.abs(r.x_nudge) > 1e-6 || Math.abs(r.y_nudge) > 1e-6;
    const hasRoto = r.rotoscope !== 'Normal (Default)';
    if (hasColor || hasFont || hasNudge || hasRoto) {
      overrides.push({
        word_index: idx,
        text_override: null,
        font_override: hasFont ? r.font.trim() : null,
        color_override: hasColor ? r.color.trim() : null,
        x_nudge: r.x_nudge,
        y_nudge: r.y_nudge,
        rotoscope_override: r.rotoscope,
      });
    }
  });
  return { words, overrides };
}
