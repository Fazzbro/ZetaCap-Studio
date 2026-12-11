import React from 'react';
import { FolderOpen, Loader2, Play, Square } from 'lucide-react';
import type { ProgressEventPayload, ScreenMode } from '../types/studio';

interface TopStudioNavProps {
  screen: ScreenMode;
  onScreenChange: (mode: ScreenMode) => void;
  activeJob: ProgressEventPayload | null;
  onCancelJob: () => void;
  onOpenOutput: () => void;
  onRenderVideo: () => void;
  hasMedia: boolean;
}

export const TopStudioNav: React.FC<TopStudioNavProps> = ({
  screen,
  onScreenChange,
  activeJob,
  onCancelJob,
  onOpenOutput,
  onRenderVideo,
  hasMedia,
}) => {
  const navItems: { id: ScreenMode; label: string }[] = [
    { id: 'prep', label: 'Prep & Silence Cut' },
    { id: 'studio', label: 'Caption Studio' },
  ];

  return (
    <header className="w-full border-b border-[#E5E4DF] bg-[#FBFBF9]/90 backdrop-blur-sm sticky top-0 z-40">
      <div className="max-w-[1200px] mx-auto px-6 h-[60px] flex items-center justify-between gap-4">
        {/* Left: Restrained lowercase Werk wordmark */}
        <div className="flex items-center gap-3.5">
          <span className="text-[19px] font-semibold tracking-[-0.04em] text-[#141413] select-none">
            zetacap
          </span>
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.06em] px-2 py-0.5 rounded-full bg-[#F2EFE9] border border-[#E5E4DF] text-[#787670]">
            STUDIO 3.0
          </span>
        </div>

        {/* Center: Clean segmented pill switcher */}
        <nav className="hidden md:flex items-center gap-1 p-1 rounded-full bg-[#F2EFE9] border border-[#E5E4DF]">
          {navItems.map((item) => {
            const active = screen === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => onScreenChange(item.id)}
                className={`px-3.5 py-1 rounded-full text-[12px] font-medium transition-colors cursor-pointer ${
                  active
                    ? 'bg-[#FFFFFF] text-[#141413] shadow-[0_1px_2px_rgba(20,20,19,0.06)]'
                    : 'text-[#787670] hover:text-[#141413]'
                }`}
              >
                {item.label}
              </button>
            );
          })}
        </nav>

        {/* Right: Job status + Open Folder + Champagne Pill CTA */}
        <div className="flex items-center gap-2.5">
          {activeJob ? (
            <div className="flex items-center gap-2 px-3 py-1 rounded-full bg-[#F2EFE9] border border-[#E5E4DF]">
              <Loader2 className="w-3 h-3 animate-spin text-[#141413]" />
              <span className="text-[11px] font-medium text-[#141413] max-w-[170px] truncate">
                {activeJob.message}
              </span>
              <span className="font-mono-tech text-[10px] text-[#787670]">
                {Math.round(activeJob.fraction * 100)}%
              </span>
              <button
                type="button"
                onClick={onCancelJob}
                title="Cancel active job"
                className="p-0.5 rounded-full hover:bg-[#E5E4DF] text-[#787670] hover:text-[#141413] cursor-pointer"
              >
                <Square className="w-2.5 h-2.5 fill-current" />
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={onOpenOutput}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] font-medium text-[#141413] hover:bg-[#F2EFE9] transition-colors cursor-pointer"
            >
              <FolderOpen className="w-3 h-3 text-[#787670]" />
              <span>Outputs</span>
            </button>
          )}

          <button
            type="button"
            onClick={onRenderVideo}
            disabled={Boolean(activeJob)}
            className={`inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full text-[12px] font-medium transition-all cursor-pointer ${
              activeJob
                ? 'bg-[#F2EFE9] text-[#787670] cursor-not-allowed'
                : hasMedia
                  ? 'bg-[#141413] text-[#FBFBF9] hover:bg-[#262624]'
                  : 'bg-[#E5DFC5] text-[#181816] hover:bg-[#DCD4B4]'
            }`}
          >
            <Play className="w-3 h-3 fill-current" />
            <span>Render Video</span>
          </button>
        </div>
      </div>
    </header>
  );
};
