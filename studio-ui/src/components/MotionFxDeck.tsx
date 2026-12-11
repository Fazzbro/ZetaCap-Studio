import React, { useState } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import {
  MOTION_PRESET_CATALOG,
  type MotionCuePropsData,
  type MotionPresetId,
} from '../motion/MotionOverlayRenderer';
import type { MotionCue } from '../types/studio';

interface MotionFxDeckProps {
  cues: MotionCue[];
  playheadSec: number;
  onChangeCues: (cues: MotionCue[]) => void;
  onSeekTo: (sec: number) => void;
}

export const MotionFxDeck: React.FC<MotionFxDeckProps> = ({
  cues,
  playheadSec,
  onChangeCues,
  onSeekTo,
}) => {
  const [selectedId, setSelectedId] = useState<string | null>(cues[0]?.id ?? null);
  const [presetToAdd, setPresetToAdd] = useState<MotionPresetId>('editorial_lower_third');

  const activeCue = cues.find((c) => c.id === selectedId) ?? cues[0] ?? null;

  const handleAddCue = () => {
    const template =
      MOTION_PRESET_CATALOG.find((t) => t.id === presetToAdd) ?? MOTION_PRESET_CATALOG[0];
    const id = `cue_${Date.now().toString(36)}`;
    const start = Number(Math.max(0, playheadSec).toFixed(2));
    const nextCue: MotionCue = {
      id,
      preset: template.id,
      start_sec: start,
      duration_sec: 3.0,
      placement: 'Text In Front of Speaker (Unmasked - Layer 4)',
      x_offset: 0,
      y_offset: template.id === 'editorial_lower_third' ? 280 : 0,
      scale: 1.0,
      motion_blur: true,
      props: { ...template.defaultProps },
    };
    onChangeCues([...cues, nextCue]);
    setSelectedId(id);
    onSeekTo(start + 0.6);
  };

  const updateActive = (patch: Partial<MotionCue>) => {
    if (!activeCue) return;
    onChangeCues(cues.map((c) => (c.id === activeCue.id ? { ...c, ...patch } : c)));
  };

  const updateActiveProps = (patch: Partial<MotionCuePropsData>) => {
    if (!activeCue) return;
    updateActive({ props: { ...(activeCue.props || {}), ...patch } });
  };

  const deleteCue = (id: string) => {
    const next = cues.filter((c) => c.id !== id);
    onChangeCues(next);
    if (selectedId === id) {
      setSelectedId(next[0]?.id ?? null);
    }
  };

  return (
    <div className="space-y-4">
      {/* Add New Motion Cue Row */}
      <div className="p-3 rounded-[12px] bg-[#F2EFE9] border border-[#E5E4DF] space-y-2.5">
        <div className="flex items-center justify-between">
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.06em] text-[#787670]">
            CINETIC + HAUTE MOTION FX
          </span>
          <span className="font-mono-tech text-[10px] text-[#787670]">
            {cues.length} active
          </span>
        </div>

        <div className="flex items-center gap-2">
          <select
            value={presetToAdd}
            onChange={(e) => setPresetToAdd(e.target.value as MotionPresetId)}
            className="flex-1 px-2.5 py-1.5 rounded-[6px] bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] text-[#141413] outline-none"
          >
            {MOTION_PRESET_CATALOG.map((item) => (
              <option key={item.id} value={item.id}>
                {item.label}
              </option>
            ))}
          </select>

          <button
            type="button"
            onClick={handleAddCue}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[#E5DFC5] text-[#181816] text-[11.5px] font-medium hover:bg-[#DBD3B2] cursor-pointer shrink-0"
          >
            <Plus className="w-3 h-3" />
            <span>Add at Playhead</span>
          </button>
        </div>
      </div>

      {/* Cue Selector Strip */}
      {cues.length === 0 ? (
        <p className="text-[12px] text-[#787670] py-3">
          No motion-graphic overlays added yet. Pick a template above to layer animated lower
          thirds, odometer counters, UI cards, kinetic callouts, or fluted glass onto your video.
        </p>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          {cues.map((c, idx) => {
            const isSel = activeCue?.id === c.id;
            const meta = MOTION_PRESET_CATALOG.find((m) => m.id === c.preset);
            return (
              <button
                key={c.id}
                type="button"
                onClick={() => {
                  setSelectedId(c.id);
                  onSeekTo(c.start_sec + Math.min(0.6, c.duration_sec * 0.3));
                }}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-medium border cursor-pointer ${
                  isSel
                    ? 'bg-[#141413] text-[#FBFBF9] border-[#141413]'
                    : 'bg-[#FBFBF9] text-[#141413] border-[#E5E4DF]'
                }`}
              >
                <span className="font-mono-tech text-[9.5px] opacity-75">#{idx + 1}</span>
                <span>{meta?.label ?? c.preset}</span>
                <span className="font-mono-tech text-[9.5px] opacity-70">
                  {c.start_sec.toFixed(1)}s
                </span>
              </button>
            );
          })}
        </div>
      )}

      {/* Selected Cue Inspector */}
      {activeCue && (
        <div className="pt-3 border-t border-[#EFECE6] space-y-3">
          <div className="flex items-center justify-between">
            <span className="text-[12px] font-medium text-[#141413]">Cue Properties</span>
            <button
              type="button"
              onClick={() => deleteCue(activeCue.id)}
              className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[#FDF2F2] border border-[#E5C5C5] text-[10.5px] text-[#7A1E1E] cursor-pointer"
            >
              <Trash2 className="w-3 h-3" />
              <span>Remove</span>
            </button>
          </div>

          <div className="grid grid-cols-2 gap-2.5">
            <label className="space-y-1">
              <span className="text-[11px] text-[#787670]">Start (s)</span>
              <input
                type="number"
                step={0.1}
                min={0}
                value={activeCue.start_sec}
                onChange={(e) => {
                  const v = Math.max(0, parseFloat(e.target.value) || 0);
                  updateActive({ start_sec: v });
                  onSeekTo(v + 0.4);
                }}
                className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11.5px]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] text-[#787670]">Duration (s)</span>
              <input
                type="number"
                step={0.1}
                min={0.3}
                value={activeCue.duration_sec}
                onChange={(e) =>
                  updateActive({ duration_sec: Math.max(0.3, parseFloat(e.target.value) || 1.0) })
                }
                className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11.5px]"
              />
            </label>
          </div>

          <label className="block space-y-1">
            <span className="text-[11px] text-[#787670]">Headline / Title</span>
            <input
              type="text"
              value={activeCue.props?.title ?? ''}
              onChange={(e) => updateActiveProps({ title: e.target.value })}
              className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px]"
            />
          </label>

          {activeCue.preset !== 'kinetic_callout' && activeCue.preset !== 'ui_terminal_card' && (
            <label className="block space-y-1">
              <span className="text-[11px] text-[#787670]">Subtitle</span>
              <input
                type="text"
                value={activeCue.props?.subtitle ?? ''}
                onChange={(e) => updateActiveProps({ subtitle: e.target.value })}
                className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px]"
              />
            </label>
          )}

          {activeCue.preset === 'odometer_metric' && (
            <div className="grid grid-cols-3 gap-2">
              <label className="space-y-1">
                <span className="text-[11px] text-[#787670]">Target #</span>
                <input
                  type="number"
                  value={activeCue.props?.metricValue ?? 1840}
                  onChange={(e) =>
                    updateActiveProps({ metricValue: parseFloat(e.target.value) || 0 })
                  }
                  className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11.5px]"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-[#787670]">Prefix</span>
                <input
                  type="text"
                  value={activeCue.props?.metricPrefix ?? ''}
                  onChange={(e) => updateActiveProps({ metricPrefix: e.target.value })}
                  className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[11.5px]"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-[#787670]">Suffix</span>
                <input
                  type="text"
                  value={activeCue.props?.metricSuffix ?? ''}
                  onChange={(e) => updateActiveProps({ metricSuffix: e.target.value })}
                  className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[11.5px]"
                />
              </label>
            </div>
          )}

          {activeCue.preset === 'ui_terminal_card' && (
            <div className="grid grid-cols-2 gap-2">
              <label className="space-y-1">
                <span className="text-[11px] text-[#787670]">Command</span>
                <input
                  type="text"
                  value={activeCue.props?.commandText ?? ''}
                  onChange={(e) => updateActiveProps({ commandText: e.target.value })}
                  className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11px]"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[11px] text-[#787670]">Done Status</span>
                <input
                  type="text"
                  value={activeCue.props?.statusLabel ?? ''}
                  onChange={(e) => updateActiveProps({ statusLabel: e.target.value })}
                  className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[11.5px]"
                />
              </label>
            </div>
          )}

          {activeCue.preset === 'kinetic_callout' && (
            <label className="block space-y-1">
              <span className="text-[11px] text-[#787670]">Emphasized Word</span>
              <input
                type="text"
                value={activeCue.props?.accentWord ?? ''}
                onChange={(e) => updateActiveProps({ accentWord: e.target.value })}
                className="w-full px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[12px]"
              />
            </label>
          )}

          {/* Colors Row */}
          <div className="flex flex-wrap items-center gap-2 pt-1">
            {(
              [
                ['Accent', 'accent', '#E5DFC5'],
                ['Surface', 'surface', '#141413'],
                ['Text', 'textColor', '#FBFBF9'],
              ] as const
            ).map(([lbl, key, fallback]) => (
              <label
                key={key}
                className="inline-flex items-center gap-1.5 px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] cursor-pointer"
              >
                <input
                  type="color"
                  value={(activeCue.props?.[key] as string) || fallback}
                  onChange={(e) => updateActiveProps({ [key]: e.target.value.toUpperCase() })}
                  className="w-3.5 h-3.5 border-0 p-0 bg-transparent cursor-pointer"
                />
                <span className="font-mono-tech text-[10px] text-[#787670]">{lbl}</span>
              </label>
            ))}
          </div>

          {/* Position & Scale */}
          <div className="grid grid-cols-3 gap-2">
            <label className="space-y-1">
              <span className="text-[10.5px] text-[#787670]">X Offset</span>
              <input
                type="number"
                step={10}
                value={activeCue.x_offset}
                onChange={(e) => updateActive({ x_offset: parseInt(e.target.value, 10) || 0 })}
                className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11px]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[10.5px] text-[#787670]">Y Offset</span>
              <input
                type="number"
                step={10}
                value={activeCue.y_offset}
                onChange={(e) => updateActive({ y_offset: parseInt(e.target.value, 10) || 0 })}
                className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11px]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[10.5px] text-[#787670]">Scale</span>
              <input
                type="number"
                step={0.05}
                min={0.3}
                max={2.5}
                value={activeCue.scale}
                onChange={(e) =>
                  updateActive({ scale: Math.max(0.3, parseFloat(e.target.value) || 1.0) })
                }
                className="w-full px-2 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] font-mono-tech text-[11px]"
              />
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <select
              value={activeCue.placement}
              onChange={(e) => updateActive({ placement: e.target.value })}
              className="px-2.5 py-1 rounded-[6px] bg-[#FBFBF9] border border-[#E5E4DF] text-[11px]"
            >
              <option value="Text In Front of Speaker (Unmasked - Layer 4)">
                In Front of Speaker
              </option>
              <option value="Text Behind Speaker (Masked - Layer 2)">
                Behind Speaker (Rotoscope)
              </option>
            </select>

            <label className="inline-flex items-center gap-1.5 text-[11.5px] text-[#141413] cursor-pointer">
              <input
                type="checkbox"
                checked={activeCue.motion_blur}
                onChange={(e) => updateActive({ motion_blur: e.target.checked })}
                className="accent-[#141413]"
              />
              <span>Shutter Motion Blur</span>
            </label>
          </div>
        </div>
      )}
    </div>
  );
};
