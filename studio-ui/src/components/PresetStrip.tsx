import React from 'react';
import { FolderOpen, RotateCcw, Save, Layers } from 'lucide-react';
import type { PresetInfo, RenderSettings } from '../types/studio';

interface PresetStripProps {
  presets: PresetInfo[];
  activePresetName: string | null;
  settings: RenderSettings;
  onApplyPreset: (nameOrPath: string) => void;
  onOpenPresetFile: () => void;
  onSavePresetFile: () => void;
  onResetWorkspace: () => void;
  onToggleMultiPresetMode: (mode: string) => void;
  onTogglePoolPreset: (name: string) => void;
}

export const PresetStrip: React.FC<PresetStripProps> = ({
  presets,
  activePresetName,
  settings,
  onApplyPreset,
  onOpenPresetFile,
  onSavePresetFile,
  onResetWorkspace,
  onToggleMultiPresetMode,
  onTogglePoolPreset,
}) => {
  const poolEnabled = settings.multi_preset_mode !== 'Single Preset (Disabled)';

  return (
    <div className="rounded-[16px] bg-[#F2EFE9] border border-[#E5E4DF] p-4 space-y-3.5">
      {/* Row 1: Single Project Workspace Actions */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.06em] text-[#787670]">
            PRESET WORKBENCH
          </span>
          <h2 className="text-[14px] font-medium text-[#141413]">
            Style Profiles &amp; .zeta Bundles
          </h2>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <button
            type="button"
            onClick={onSavePresetFile}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium text-[#141413] hover:bg-[#FBFBF9] transition-colors cursor-pointer"
          >
            <Save className="w-3 h-3 text-[#787670]" />
            <span>Save .zeta</span>
          </button>
          <button
            type="button"
            onClick={onOpenPresetFile}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium text-[#141413] hover:bg-[#FBFBF9] transition-colors cursor-pointer"
          >
            <FolderOpen className="w-3 h-3 text-[#787670]" />
            <span>Load</span>
          </button>
          <button
            type="button"
            onClick={onResetWorkspace}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium text-[#787670] hover:text-[#141413] transition-colors cursor-pointer"
          >
            <RotateCcw className="w-3 h-3" />
            <span>Reset</span>
          </button>
        </div>
      </div>

      {/* Row 2: Built-in Preset Capsules */}
      <div className="flex flex-wrap gap-1.5">
        {presets.map((p) => {
          const isSelected = activePresetName === p.name;
          return (
            <button
              key={p.path}
              type="button"
              onClick={() => onApplyPreset(p.path)}
              className={`px-3 py-1 rounded-full text-[11.5px] font-medium transition-colors cursor-pointer border ${
                isSelected
                  ? 'bg-[#141413] text-[#FBFBF9] border-[#141413]'
                  : 'bg-[#FFFFFF] text-[#141413] border-[#E5E4DF] hover:border-[#141413]/40'
              }`}
            >
              {p.name}
            </button>
          );
        })}
      </div>

      {/* Row 3: Multi-Preset Alternating Choreography */}
      <div className="pt-2.5 border-t border-[#E5E4DF] space-y-2">
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[#141413]">
            <Layers className="w-3.5 h-3.5 text-[#787670]" />
            <span>Alternating Pool</span>
            <span className="font-mono-tech text-[10px] text-[#787670]">
              ({settings.multi_preset_pool.length} active)
            </span>
          </span>

          <select
            value={settings.multi_preset_mode}
            onChange={(e) => onToggleMultiPresetMode(e.target.value)}
            className="px-2.5 py-1 rounded-[6px] bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] text-[#141413] outline-none"
          >
            <option value="Single Preset (Disabled)">Single Preset (Disabled)</option>
            <option value="Sequential Alternating (A -> B -> C)">Sequential (A → B → C)</option>
            <option value="Random Shuffle">Random Shuffle</option>
          </select>
        </div>

        {poolEnabled && presets.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-1">
            {presets.map((p) => {
              const inPool = settings.multi_preset_pool.includes(p.name);
              return (
                <button
                  key={`pool-${p.name}`}
                  type="button"
                  onClick={() => onTogglePoolPreset(p.name)}
                  className={`px-2.5 py-0.5 rounded-full text-[10.5px] font-mono-tech transition-colors cursor-pointer border ${
                    inPool
                      ? 'bg-[#E5DFC5] text-[#181816] border-[#181816]/30'
                      : 'bg-transparent text-[#787670] border-[#E5E4DF] hover:text-[#141413]'
                  }`}
                >
                  {inPool ? `✓ ${p.name}` : `+ ${p.name}`}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
