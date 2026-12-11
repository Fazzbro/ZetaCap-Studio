import React, { useMemo, useState } from 'react';
import {
  Plus,
  Redo2,
  RotateCcw,
  Search,
  Sparkles,
  Trash2,
  Undo2,
} from 'lucide-react';
import { ROTO_MODES, type WordRow } from '../types/studio';

interface WordMatrixEditorProps {
  rows: WordRow[];
  selectedIndices: number[];
  canUndo: boolean;
  canRedo: boolean;
  onSelectRow: (idx: number, multi: boolean) => void;
  onClearSelection: () => void;
  onEditWordText: (idx: number, text: string) => void;
  onEditWordTime: (idx: number, start: number, end: number) => void;
  onEditWordOverride: (
    idx: number,
    patch: Partial<Pick<WordRow, 'color' | 'font' | 'x_nudge' | 'y_nudge' | 'rotoscope'>>,
  ) => void;
  onAddWord: (text: string) => void;
  onRemoveSelected: () => void;
  onResetSelectedOverrides: () => void;
  onReplaceAll: (query: string, replacement: string) => void;
  onUndo: () => void;
  onRedo: () => void;
  onTranscribe: () => void;
  onSeekToWord: (startSec: number) => void;
}

export const WordMatrixEditor: React.FC<WordMatrixEditorProps> = ({
  rows,
  selectedIndices,
  canUndo,
  canRedo,
  onSelectRow,
  onClearSelection,
  onEditWordText,
  onEditWordTime,
  onEditWordOverride,
  onAddWord,
  onRemoveSelected,
  onResetSelectedOverrides,
  onReplaceAll,
  onUndo,
  onRedo,
  onTranscribe,
  onSeekToWord,
}) => {
  const [searchQuery, setSearchQuery] = useState('');
  const [replaceQuery, setReplaceQuery] = useState('');
  const [searchOnlyMode, setSearchOnlyMode] = useState(false);
  const [newWordDraft, setNewWordDraft] = useState('');

  const visibleIndices = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!searchOnlyMode || !q) {
      return rows.map((_, i) => i);
    }
    return rows
      .map((r, i) => (r.word.toLowerCase().includes(q) ? i : -1))
      .filter((i) => i >= 0);
  }, [rows, searchQuery, searchOnlyMode]);

  const handleAdd = () => {
    const text = newWordDraft.trim() || 'word';
    onAddWord(text);
    setNewWordDraft('');
  };

  return (
    <div className="rounded-[16px] bg-[#FFFFFF] border border-[#E5E4DF] flex flex-col h-full overflow-hidden">
      {/* Header Bar */}
      <div className="px-4 py-3.5 border-b border-[#EFECE6] flex flex-wrap items-center justify-between gap-3">
        <div>
          <span className="font-mono-tech text-[10px] uppercase tracking-[0.06em] text-[#787670]">
            TRANSCRIPT MATRIX
          </span>
          <div className="flex items-center gap-2">
            <h2 className="text-[14px] font-medium text-[#141413]">
              Word Timing &amp; Override Ledger
            </h2>
            <span className="font-mono-tech text-[10.5px] px-2 py-0.5 rounded-full bg-[#F2EFE9] text-[#787670]">
              {rows.length} words
            </span>
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={onUndo}
            disabled={!canUndo}
            title="Undo"
            className="p-1.5 rounded-full border border-[#E5E4DF] bg-[#FFFFFF] text-[#141413] disabled:opacity-35 hover:bg-[#F2EFE9] cursor-pointer"
          >
            <Undo2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onRedo}
            disabled={!canRedo}
            title="Redo"
            className="p-1.5 rounded-full border border-[#E5E4DF] bg-[#FFFFFF] text-[#141413] disabled:opacity-35 hover:bg-[#F2EFE9] cursor-pointer"
          >
            <Redo2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onTranscribe}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[#E5DFC5] text-[#181816] text-[11.5px] font-medium hover:bg-[#DBD3B2] transition-colors cursor-pointer"
          >
            <Sparkles className="w-3 h-3" />
            <span>Transcribe Video</span>
          </button>
        </div>
      </div>

      {/* Toolbar: Search, Replace & Selection Actions */}
      <div className="px-4 py-2.5 bg-[#FBFBF9] border-b border-[#EFECE6] flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative flex items-center">
            <Search className="w-3 h-3 text-[#787670] absolute left-2.5 pointer-events-none" />
            <input
              type="text"
              placeholder="Search words..."
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              className="pl-7 pr-2.5 py-1 w-[135px] rounded-[6px] bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] text-[#141413] outline-none focus:border-[#141413]"
            />
          </div>
          <label className="inline-flex items-center gap-1 text-[11px] text-[#787670] cursor-pointer select-none">
            <input
              type="checkbox"
              checked={searchOnlyMode}
              onChange={(e) => setSearchOnlyMode(e.target.checked)}
              className="accent-[#141413]"
            />
            <span>Filter</span>
          </label>
          <input
            type="text"
            placeholder="Replace with..."
            value={replaceQuery}
            onChange={(e) => setReplaceQuery(e.target.value)}
            className="px-2.5 py-1 w-[115px] rounded-[6px] bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] text-[#141413] outline-none focus:border-[#141413]"
          />
          <button
            type="button"
            onClick={() => onReplaceAll(searchQuery, replaceQuery)}
            className="px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium text-[#141413] hover:bg-[#F2EFE9] cursor-pointer"
          >
            Replace All
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          <input
            type="text"
            placeholder="New word..."
            value={newWordDraft}
            onChange={(e) => setNewWordDraft(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && handleAdd()}
            className="px-2.5 py-1 w-[95px] rounded-[6px] bg-[#FFFFFF] border border-[#E5E4DF] text-[11.5px] text-[#141413] outline-none focus:border-[#141413]"
          />
          <button
            type="button"
            onClick={handleAdd}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] font-medium text-[#141413] hover:bg-[#F2EFE9] cursor-pointer"
          >
            <Plus className="w-3 h-3" />
            <span>Add</span>
          </button>

          {selectedIndices.length > 0 && (
            <>
              <button
                type="button"
                onClick={onRemoveSelected}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#F2EFE9] text-[11px] font-medium text-[#141413] hover:bg-[#E5E4DF] cursor-pointer"
              >
                <Trash2 className="w-3 h-3" />
                <span>Remove ({selectedIndices.length})</span>
              </button>
              <button
                type="button"
                onClick={onResetSelectedOverrides}
                title="Reset per-word overrides"
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#FFFFFF] border border-[#E5E4DF] text-[11px] text-[#787670] hover:text-[#141413] cursor-pointer"
              >
                <RotateCcw className="w-3 h-3" />
                <span>Reset Style</span>
              </button>
              <button
                type="button"
                onClick={onClearSelection}
                className="text-[11px] text-[#787670] hover:text-[#141413] px-1.5 cursor-pointer"
              >
                Clear
              </button>
            </>
          )}
        </div>
      </div>

      {/* Word Ledger Table */}
      <div className="flex-1 min-h-[340px] max-h-[540px] overflow-auto">
        {visibleIndices.length === 0 ? (
          <div className="h-full min-h-[300px] flex flex-col items-center justify-center p-8 text-center">
            <span className="font-mono-tech text-[10px] uppercase tracking-[0.08em] text-[#787670] mb-2">
              {rows.length === 0 ? 'EMPTY TRANSCRIPT' : 'NO MATCHES'}
            </span>
            <p className="text-[12.5px] text-[#787670] max-w-[300px]">
              {rows.length === 0
                ? 'Load a video clip and click "Transcribe Video" for millisecond Whisper word sync, or add custom words manually.'
                : 'No words match your current search filter.'}
            </p>
          </div>
        ) : (
          <table className="w-full text-left border-collapse">
            <thead className="sticky top-0 z-10 bg-[#FBFBF9] border-b border-[#E5E4DF]">
              <tr className="font-mono-tech text-[10px] uppercase tracking-[0.06em] text-[#787670]">
                <th className="py-2 pl-4 pr-2 w-8">#</th>
                <th className="py-2 px-2">Word</th>
                <th className="py-2 px-2 w-[68px]">Start</th>
                <th className="py-2 px-2 w-[68px]">End</th>
                <th className="py-2 px-2 w-[84px]">Color</th>
                <th className="py-2 px-2 w-[92px]">Font</th>
                <th className="py-2 px-2 w-[54px]">X</th>
                <th className="py-2 px-2 w-[54px]">Y</th>
                <th className="py-2 pl-2 pr-4 w-[105px]">Roto</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#EFECE6] text-[12px]">
              {visibleIndices.map((realIdx) => {
                const row = rows[realIdx];
                const isSel = selectedIndices.includes(realIdx);
                return (
                  <tr
                    key={`${row.id}-${realIdx}`}
                    className={`transition-colors ${
                      isSel ? 'bg-[#F3F2FA]' : 'hover:bg-[#FBFBF9]'
                    }`}
                  >
                    <td className="py-1.5 pl-4 pr-2">
                      <button
                        type="button"
                        onClick={(e) => {
                          onSelectRow(realIdx, e.ctrlKey || e.metaKey);
                          onSeekToWord(row.start);
                        }}
                        className={`font-mono-tech text-[10.5px] px-1.5 py-0.5 rounded cursor-pointer ${
                          isSel
                            ? 'bg-[#141413] text-[#FBFBF9]'
                            : 'text-[#787670] hover:text-[#141413]'
                        }`}
                      >
                        {realIdx + 1}
                      </button>
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="text"
                        value={row.word}
                        onChange={(e) => onEditWordText(realIdx, e.target.value)}
                        className="w-full min-w-[78px] px-2 py-0.5 rounded bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] focus:bg-[#FFFFFF] text-[#141413] font-medium outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="number"
                        step={0.02}
                        min={0}
                        value={Number(row.start.toFixed(2))}
                        onChange={(e) =>
                          onEditWordTime(realIdx, parseFloat(e.target.value) || 0, row.end)
                        }
                        className="w-full px-1.5 py-0.5 rounded font-mono-tech text-[11px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] focus:bg-[#FFFFFF] outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="number"
                        step={0.02}
                        min={0}
                        value={Number(row.end.toFixed(2))}
                        onChange={(e) =>
                          onEditWordTime(realIdx, row.start, parseFloat(e.target.value) || 0)
                        }
                        className="w-full px-1.5 py-0.5 rounded font-mono-tech text-[11px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] focus:bg-[#FFFFFF] outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="text"
                        value={row.color}
                        onChange={(e) => onEditWordOverride(realIdx, { color: e.target.value })}
                        className="w-full px-1.5 py-0.5 rounded font-mono-tech text-[10.5px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] focus:bg-[#FFFFFF] outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="text"
                        value={row.font}
                        onChange={(e) => onEditWordOverride(realIdx, { font: e.target.value })}
                        className="w-full px-1.5 py-0.5 rounded text-[11px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] focus:bg-[#FFFFFF] outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="number"
                        step={1}
                        value={row.x_nudge}
                        onChange={(e) =>
                          onEditWordOverride(realIdx, { x_nudge: parseFloat(e.target.value) || 0 })
                        }
                        className="w-full px-1 py-0.5 rounded font-mono-tech text-[10.5px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] outline-none"
                      />
                    </td>
                    <td className="py-1.5 px-2">
                      <input
                        type="number"
                        step={1}
                        value={row.y_nudge}
                        onChange={(e) =>
                          onEditWordOverride(realIdx, { y_nudge: parseFloat(e.target.value) || 0 })
                        }
                        className="w-full px-1 py-0.5 rounded font-mono-tech text-[10.5px] text-[#787670] bg-transparent border border-transparent hover:border-[#E5E4DF] focus:border-[#141413] outline-none"
                      />
                    </td>
                    <td className="py-1.5 pl-2 pr-4">
                      <select
                        value={row.rotoscope}
                        onChange={(e) =>
                          onEditWordOverride(realIdx, { rotoscope: e.target.value })
                        }
                        className="w-full px-1.5 py-0.5 rounded bg-transparent border border-transparent hover:border-[#E5E4DF] text-[10.5px] text-[#787670] outline-none"
                      >
                        {ROTO_MODES.map((m) => (
                          <option key={m} value={m}>
                            {shortRotoLabel(m)}
                          </option>
                        ))}
                      </select>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
};

function shortRotoLabel(mode: string): string {
  const lower = mode.toLowerCase();
  if (lower.includes('behind')) return 'Behind';
  if (lower.includes('in front')) return 'In Front';
  if (lower.includes('outline')) return 'Outline';
  if (lower.includes('deleted')) return 'Deleted';
  return 'Normal';
}
