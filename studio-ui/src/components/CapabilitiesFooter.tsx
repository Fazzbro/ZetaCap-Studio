import React, { useState } from 'react';
import { Check, Loader2, Terminal, HeartHandshake, AlertCircle } from 'lucide-react';
import type { McpStatusDto } from '../lib/tauri';

interface CapabilitiesFooterProps {
  outputDir: string;
  whisperDir: string;
  mcpStatus: McpStatusDto | null;
  onRegisterMcp: () => Promise<McpStatusDto>;
}

export const CapabilitiesFooter: React.FC<CapabilitiesFooterProps> = ({
  outputDir,
  whisperDir,
  mcpStatus,
  onRegisterMcp,
}) => {
  const [busy, setBusy] = useState(false);
  const [feedback, setFeedback] = useState<{ ok: boolean; text: string } | null>(null);

  const handleClick = async () => {
    setBusy(true);
    setFeedback(null);
    try {
      const res = await onRegisterMcp();
      setFeedback({
        ok: true,
        text: `Connected (${res.config_path}). Restart Claude Desktop to activate.`,
      });
    } catch (err) {
      setFeedback({
        ok: false,
        text: String(err),
      });
    } finally {
      setBusy(false);
    }
  };

  const isRegistered = Boolean(mcpStatus?.registered);

  return (
    <footer className="rounded-t-[24px] bg-[#0F0F0E] text-[#FBFBF9] px-8 pt-10 pb-8 space-y-8 mt-4">
      <div className="flex flex-col md:flex-row md:items-center justify-between gap-6 pb-8 border-b border-white/10">
        <div className="space-y-1.5 max-w-[520px]">
          <div className="flex items-center gap-2.5">
            <h3 className="text-[18px] font-medium tracking-[-0.02em]">
              Local Models &amp; Agent Automation
            </h3>
            {isRegistered && (
              <span className="font-mono-tech text-[10px] px-2 py-0.5 rounded-full bg-[#1C2A1E] text-[#A7F3D0] border border-[#2E5233]">
                MCP REGISTERED
              </span>
            )}
          </div>
          <p className="font-mono-tech text-[11px] text-[#A8A59C] truncate">
            Output: {outputDir} · Models: {whisperDir}
          </p>
          {feedback && (
            <p
              className={`font-mono-tech text-[11px] flex items-center gap-1.5 pt-1 ${
                feedback.ok ? 'text-[#A7F3D0]' : 'text-[#FCA5A5]'
              }`}
            >
              {feedback.ok ? (
                <Check className="w-3.5 h-3.5 shrink-0" />
              ) : (
                <AlertCircle className="w-3.5 h-3.5 shrink-0" />
              )}
              <span className="break-all">{feedback.text}</span>
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <button
            type="button"
            onClick={handleClick}
            disabled={busy}
            className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full border text-[11.5px] font-medium transition-colors cursor-pointer disabled:opacity-60 ${
              isRegistered
                ? 'bg-[#18221A] border-[#2E5233] text-[#D1FAE5] hover:bg-[#202E23]'
                : 'bg-[#1C1C1A] border-white/15 text-[#FBFBF9] hover:bg-[#2A2A27]'
            }`}
          >
            {busy ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin text-[#E5DFC5]" />
            ) : isRegistered ? (
              <Check className="w-3.5 h-3.5 text-[#A7F3D0]" />
            ) : (
              <Terminal className="w-3.5 h-3.5 text-[#E5DFC5]" />
            )}
            <span>
              {busy
                ? 'Registering...'
                : isRegistered
                  ? 'Claude MCP Connected (Update)'
                  : 'Register Claude MCP'}
            </span>
          </button>

          <a
            href="https://paypal.me/zetabyteIN"
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[#E5DFC5] text-[#181816] text-[11.5px] font-medium hover:bg-[#DBD3B2] transition-colors"
          >
            <HeartHandshake className="w-3.5 h-3.5" />
            <span>Support @zetabyteIN</span>
          </a>
        </div>
      </div>

      <div className="flex items-end justify-between">
        <span className="text-[42px] md:text-[56px] font-semibold tracking-[-0.05em] leading-none text-white/[0.14] select-none">
          zetacap
        </span>
        <span className="font-mono-tech text-[10.5px] text-[#787670]">
          OPEN DESKTOP EDITION · MIT
        </span>
      </div>
    </footer>
  );
};
