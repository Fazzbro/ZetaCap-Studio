import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open, save } from '@tauri-apps/plugin-dialog';
import {
  DEFAULT_RENDER_SETTINGS,
  type AudioSegment,
  type InitialStateDto,
  type PresetInfo,
  type PreviewResponseDto,
  type ProbeVideoDto,
  type ProgressEventPayload,
  type RenderSettings,
  type WordOverride,
  type WordTimestamp,
  type ZoomKeyframe,
} from '../types/studio';

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__);
}

export function toAssetUrl(filePath: string): string {
  if (!filePath) return '';
  return isTauriRuntime() ? convertFileSrc(filePath) : filePath;
}

export async function fetchInitialState(): Promise<InitialStateDto> {
  if (!isTauriRuntime()) {
    return {
      default_settings: DEFAULT_RENDER_SETTINGS,
      presets: [
        { name: 'clean white', path: 'presets/clean white.zeta', format: 'Zeta' },
        { name: 'green glow', path: 'presets/green glow.zeta', format: 'Zeta' },
        { name: 'liquid glass', path: 'presets/liquid glass.zeta', format: 'Zeta' },
        { name: 'mix portrait', path: 'presets/mix portrait.zeta', format: 'Zeta' },
        { name: 'white in red', path: 'presets/white in red.zeta', format: 'Zeta' },
      ],
      builtin_fonts: [
        'Poppins Bold',
        'Sans-Serif Bold',
        'Helvetica Bold',
        'Helvetica Oblique',
        'SF Pro Display',
        'Fraunces',
        'Poppins Medium',
        'Mojangles',
      ],
      output_dir: 'output',
      presets_dir: 'presets',
      whisper_dir: '~/.zetacap/ai_models/whisper',
    };
  }
  return invoke<InitialStateDto>('get_initial_state');
}

export async function listPresetsCmd(): Promise<PresetInfo[]> {
  if (!isTauriRuntime()) return [];
  return invoke<PresetInfo[]>('list_presets');
}

export async function loadPresetCmd(nameOrPath: string): Promise<[string, RenderSettings]> {
  if (!isTauriRuntime()) {
    return [nameOrPath, { ...DEFAULT_RENDER_SETTINGS }];
  }
  return invoke<[string, RenderSettings]>('load_preset', { nameOrPath });
}

export async function savePresetCmd(path: string, settings: RenderSettings): Promise<string> {
  if (!isTauriRuntime()) return path;
  return invoke<string>('save_preset', { path, settings });
}

export async function probeVideoCmd(path: string): Promise<ProbeVideoDto> {
  if (!isTauriRuntime()) {
    return { duration_sec: 18.5, width: 1080, height: 1920, fps: 30 };
  }
  return invoke<ProbeVideoDto>('probe_video', { path });
}

export async function renderStylePreviewCmd(params: {
  settings: RenderSettings;
  words: WordTimestamp[];
  overrides: WordOverride[];
  timestampSec: number;
  showRawVideo: boolean;
}): Promise<PreviewResponseDto> {
  if (!isTauriRuntime()) {
    return {
      image_data_url: '',
      width: 1080,
      height: 1920,
      caption_summary: 'PREVIEW / READY',
      video_duration_sec: null,
    };
  }
  return invoke<PreviewResponseDto>('render_style_preview_cmd', {
    settings: params.settings,
    words: params.words,
    overrides: params.overrides,
    timestampSec: params.timestampSec,
    showRawVideo: params.showRawVideo,
  });
}

export async function getGeminiApiKeyStatusCmd(): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>('get_gemini_api_key_status_cmd');
}

export async function saveGeminiApiKeyCmd(apiKey: string): Promise<boolean> {
  if (!isTauriRuntime()) return apiKey.trim().length > 0;
  return invoke<boolean>('save_gemini_api_key_cmd', { apiKey });
}

export interface LocalWhisperStatus {
  ready: boolean;
  has_cli: boolean;
  has_model: boolean;
  has_python_fallback: boolean;
  model_size: string;
  model_dir: string;
  model_path: string | null;
  cli_path: string | null;
}

export async function checkLocalWhisperStatusCmd(
  accuracyLevel: string,
): Promise<LocalWhisperStatus> {
  if (!isTauriRuntime()) {
    return {
      ready: false,
      has_cli: false,
      has_model: false,
      has_python_fallback: false,
      model_size: accuracyLevel.toLowerCase().includes('fast') ? 'tiny' : 'small',
      model_dir: '~/.zetacap/ai_models/whisper',
      model_path: null,
      cli_path: null,
    };
  }
  return invoke<LocalWhisperStatus>('check_local_whisper_status_cmd', { accuracyLevel });
}

export async function downloadLocalWhisperCmd(
  accuracyLevel: string,
): Promise<LocalWhisperStatus> {
  if (!isTauriRuntime()) {
    throw new Error('Downloading local Whisper models requires the desktop app.');
  }
  return invoke<LocalWhisperStatus>('download_local_whisper_cmd', { accuracyLevel });
}

export interface ImportFontResultDto {
  font_name: string;
  installed_path: string;
  available_fonts: string[];
}

export async function importCustomFontCmd(sourcePath: string): Promise<ImportFontResultDto> {
  if (!isTauriRuntime()) {
    const parts = sourcePath.split(/[\\/]/);
    const fontName = parts[parts.length - 1] || sourcePath;
    return {
      font_name: fontName,
      installed_path: sourcePath,
      available_fonts: [fontName],
    };
  }
  return invoke<ImportFontResultDto>('import_custom_font_cmd', { sourcePath });
}

export async function transcribeVideoCmd(
  videoPath: string,
  modelSize: string,
  backend?: string,
  customVocabulary?: string[],
): Promise<WordTimestamp[]> {
  if (!isTauriRuntime()) {
    return [
      { index: 0, text: 'Precision', start: 0.0, end: 0.45 },
      { index: 1, text: 'kinetic', start: 0.46, end: 0.92 },
      { index: 2, text: 'captions', start: 0.94, end: 1.45 },
      { index: 3, text: 'built', start: 1.48, end: 1.85 },
      { index: 4, text: 'in', start: 1.86, end: 2.05 },
      { index: 5, text: 'Rust.', start: 2.06, end: 2.55 },
    ];
  }
  return invoke<WordTimestamp[]>('transcribe_video_cmd', {
    videoPath,
    modelSize,
    backend,
    customVocabulary,
  });
}

export async function analyzeFaceTrackingCmd(
  videoPath: string,
  settings: RenderSettings,
): Promise<ZoomKeyframe[]> {
  if (!isTauriRuntime()) return [];
  return invoke<ZoomKeyframe[]>('analyze_face_tracking_cmd', { videoPath, settings });
}

export async function checkSilencesCmd(
  videoPath: string,
  podcastMode: boolean,
  aggressionDb: number,
): Promise<AudioSegment[]> {
  if (!isTauriRuntime()) return [{ start: 0.0, end: 4.5 }];
  return invoke<AudioSegment[]>('check_silences_cmd', {
    videoPath,
    podcastMode,
    aggressionDb,
  });
}

export async function replaceWordsCmd(
  words: WordTimestamp[],
  query: string,
  replacement: string,
): Promise<{ words: WordTimestamp[]; count: number }> {
  if (!isTauriRuntime()) {
    const q = query.trim();
    if (!q) return { words, count: 0 };
    let count = 0;
    const next = words.map((w) => {
      if (w.text.toLowerCase().includes(q.toLowerCase())) {
        count += 1;
        return { ...w, text: w.text.replace(new RegExp(q, 'gi'), replacement) };
      }
      return w;
    });
    return { words: next, count };
  }
  return invoke<{ words: WordTimestamp[]; count: number }>('replace_words_cmd', {
    words,
    query,
    replacement,
  });
}

export async function renderFinalVideoCmd(
  settings: RenderSettings,
  words: WordTimestamp[],
  overrides: WordOverride[],
): Promise<string> {
  if (!isTauriRuntime()) {
    throw new Error('Desktop rendering requires running inside the ZetaCap Tauri app.');
  }
  return invoke<string>('render_final_video_cmd', { settings, words, overrides });
}

export async function compilePrepVideosCmd(
  clips: { path: string; start: number; end: number }[],
  musicPath: string | null,
  musicVolume: number,
): Promise<string> {
  if (!isTauriRuntime()) {
    throw new Error('Master FFmpeg compilation requires running inside the ZetaCap Tauri app.');
  }
  return invoke<string>('compile_prep_videos_cmd', {
    clips,
    musicPath,
    musicVolume,
  });
}

export async function cancelActiveJobCmd(): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke('cancel_active_job');
}

export async function openFolderCmd(path: string): Promise<void> {
  if (!isTauriRuntime()) return;
  return invoke('open_folder_cmd', { path });
}

export interface McpStatusDto {
  registered: boolean;
  config_path: string;
  command: string;
}

export async function checkClaudeMcpStatusCmd(): Promise<McpStatusDto> {
  if (!isTauriRuntime()) {
    return { registered: false, config_path: 'claude_desktop_config.json', command: '' };
  }
  return invoke<McpStatusDto>('check_claude_mcp_status_cmd');
}

export async function registerClaudeMcpCmd(): Promise<McpStatusDto> {
  if (!isTauriRuntime()) {
    throw new Error('MCP registration requires running inside the ZetaCap desktop app.');
  }
  return invoke<McpStatusDto>('register_claude_mcp_cmd');
}

export async function subscribeProgress(
  handler: (payload: ProgressEventPayload) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<ProgressEventPayload>('studio-progress', (ev) => handler(ev.payload));
}

export async function pickFilesDialog(options: {
  title: string;
  multiple?: boolean;
  filters?: { name: string; extensions: string[] }[];
}): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  const res = await open({
    title: options.title,
    multiple: Boolean(options.multiple),
    filters: options.filters,
  });
  if (!res) return [];
  return Array.isArray(res) ? res : [res];
}

export async function saveFileDialog(options: {
  title: string;
  defaultPath?: string;
  filters?: { name: string; extensions: string[] }[];
}): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return save({
    title: options.title,
    defaultPath: options.defaultPath,
    filters: options.filters,
  });
}
