import React from 'react';
import { accel, approach, liveIdle, mix, settle, stagger } from './timing';

export type MotionPresetId =
  | 'editorial_lower_third'
  | 'odometer_metric'
  | 'ui_terminal_card'
  | 'kinetic_callout'
  | 'fluted_glass_card';

export interface MotionCuePropsData {
  title?: string;
  subtitle?: string;
  metricValue?: number;
  metricPrefix?: string;
  metricSuffix?: string;
  commandText?: string;
  statusLabel?: string;
  accent?: string;
  surface?: string;
  textColor?: string;
  accentWord?: string;
}

export interface MotionCueSpec {
  id: string;
  preset: MotionPresetId | string;
  start_sec: number;
  duration_sec: number;
  placement: string;
  x_offset: number;
  y_offset: number;
  scale: number;
  motion_blur: boolean;
  props: MotionCuePropsData;
}

export const MOTION_PRESET_CATALOG: {
  id: MotionPresetId;
  label: string;
  description: string;
  defaultProps: MotionCuePropsData;
}[] = [
  {
    id: 'editorial_lower_third',
    label: 'Editorial Lower Third',
    description: 'Clean architectural speaker bar with staggered title & subtitle settle.',
    defaultProps: {
      title: 'Alex Rivera',
      subtitle: 'Product Architect · Episode 04',
      accent: '#E5DFC5',
      surface: '#141413',
      textColor: '#FBFBF9',
    },
  },
  {
    id: 'odometer_metric',
    label: 'Odometer Metric Card',
    description: 'Decelerating counter card with live progress bar and spring settle.',
    defaultProps: {
      title: 'Render Throughput',
      subtitle: 'Zero-copy RGBA NVENC pipeline',
      metricValue: 1840,
      metricPrefix: '',
      metricSuffix: ' fps',
      accent: '#E5DFC5',
      surface: '#FFFFFF',
      textColor: '#141413',
    },
  },
  {
    id: 'ui_terminal_card',
    label: 'Interactive UI / Terminal',
    description: 'Native window with animated SVG cursor click & live command reveal.',
    defaultProps: {
      title: 'zetacap --render',
      commandText: 'zetacap render --preset clean_white --nvenc',
      statusLabel: 'Compiled in 1.4s',
      accent: '#E5DFC5',
      surface: '#141413',
      textColor: '#FBFBF9',
    },
  },
  {
    id: 'kinetic_callout',
    label: 'Kinetic Type Callout',
    description: 'Staccato word-by-word rise with accent emphasis & clean exit.',
    defaultProps: {
      title: 'Zero lag. Studio grade.',
      accentWord: 'Studio',
      accent: '#FF7300',
      surface: '#141413',
      textColor: '#FFFFFF',
    },
  },
  {
    id: 'fluted_glass_card',
    label: 'Fluted Glass Optical Card',
    description: 'Multi-harmonic chromatic strata behind crisp frosted optical glass.',
    defaultProps: {
      title: 'Frame-Accurate Sync',
      subtitle: 'Whisper + YuNet + 3D Typography',
      accent: '#FF7300',
      surface: '#0F0F0E',
      textColor: '#FBFBF9',
    },
  },
];

interface MotionOverlayRendererProps {
  cue: MotionCueSpec;
  /** Local timeline seconds relative to cue.start_sec (0 .. cue.duration_sec). */
  localSec: number;
  fps: number;
  canvasWidth: number;
  canvasHeight: number;
}

/**
 * Deterministic frame-driven motion graphic renderer shared by:
 * 1. ZetaCap Studio's 60fps live React preview
 * 2. `cinetic-renderer` Remotion 4 transparent RGBA alpha exporter
 */
export const MotionOverlayRenderer: React.FC<MotionOverlayRendererProps> = ({
  cue,
  localSec,
  fps,
  canvasWidth,
  canvasHeight,
}) => {
  if (localSec < 0 || localSec > cue.duration_sec) {
    return null;
  }

  const frame = localSec * fps;
  const totalFrames = Math.max(12, cue.duration_sec * fps);
  const exitFrames = Math.min(10, totalFrames * 0.2);
  const exitStart = Math.max(0, totalFrames - exitFrames);

  const enterP = approach(frame, 0, 5.0);
  const exitQ = accel(frame, exitStart, exitFrames);
  const idle = liveIdle(frame, fps, { drift: 2.5, push: 0.003, roll: 0.06 });

  const baseScale = Math.min(canvasWidth, canvasHeight) / 1080;
  const userScale = (cue.scale || 1) * Math.max(0.55, baseScale);

  const p = cue.props || {};
  const accent = p.accent || '#E5DFC5';
  const surface = p.surface || '#141413';
  const textColor = p.textColor || '#FBFBF9';

  const containerStyle: React.CSSProperties = {
    position: 'absolute',
    inset: 0,
    pointerEvents: 'none',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    overflow: 'hidden',
  };

  const motionWrapStyle: React.CSSProperties = {
    transform: `translate3d(${cue.x_offset + idle.x}px, ${cue.y_offset + idle.y}px, 0) scale(${
      userScale * idle.scale
    }) rotate(${idle.rotate}deg)`,
    transformOrigin: 'center center',
    willChange: 'transform, opacity, filter',
  };

  return (
    <div style={containerStyle}>
      <div style={motionWrapStyle}>
        {cue.preset === 'editorial_lower_third' && (
          <EditorialLowerThird
            frame={frame}
            enterP={enterP}
            exitQ={exitQ}
            title={p.title || 'Alex Rivera'}
            subtitle={p.subtitle || 'Product Architect'}
            accent={accent}
            surface={surface}
            textColor={textColor}
          />
        )}

        {cue.preset === 'odometer_metric' && (
          <OdometerMetricCard
            frame={frame}
            enterP={enterP}
            exitQ={exitQ}
            title={p.title || 'Render Throughput'}
            subtitle={p.subtitle || 'Zero-copy RGBA pipeline'}
            targetValue={typeof p.metricValue === 'number' ? p.metricValue : 1840}
            prefix={p.metricPrefix || ''}
            suffix={p.metricSuffix || ' fps'}
            accent={accent}
            surface={surface}
            textColor={textColor}
          />
        )}

        {cue.preset === 'ui_terminal_card' && (
          <UiTerminalCard
            frame={frame}
            fps={fps}
            enterP={enterP}
            exitQ={exitQ}
            title={p.title || 'zetacap --render'}
            commandText={p.commandText || 'zetacap render --preset clean_white --nvenc'}
            statusLabel={p.statusLabel || 'Compiled in 1.4s'}
            accent={accent}
            surface={surface}
            textColor={textColor}
          />
        )}

        {cue.preset === 'kinetic_callout' && (
          <KineticCallout
            frame={frame}
            exitQ={exitQ}
            text={p.title || 'Zero lag. Studio grade.'}
            accentWord={p.accentWord || 'Studio'}
            accent={accent}
            textColor={textColor}
          />
        )}

        {cue.preset === 'fluted_glass_card' && (
          <FlutedGlassCard
            frame={frame}
            fps={fps}
            enterP={enterP}
            exitQ={exitQ}
            title={p.title || 'Frame-Accurate Sync'}
            subtitle={p.subtitle || 'Whisper + YuNet + 3D Typography'}
            accent={accent}
            textColor={textColor}
          />
        )}
      </div>
    </div>
  );
};

/* --- 1. Editorial Lower Third (Archetype Werk / Swiss) --- */
const EditorialLowerThird: React.FC<{
  frame: number;
  enterP: number;
  exitQ: number;
  title: string;
  subtitle: string;
  accent: string;
  surface: string;
  textColor: string;
}> = ({ frame, enterP, exitQ, title, subtitle, accent, surface, textColor }) => {
  const barW = settle(frame, 2, 7);
  const subP = approach(frame, 5, 5);
  const y = mix(enterP, 48, 0) + exitQ * 64;
  const opacity = Math.min(1, enterP * 1.4) * (1 - exitQ);

  return (
    <div
      style={{
        transform: `translate3d(0, ${y}px, 0)`,
        opacity,
        backgroundColor: surface,
        color: textColor,
        border: '1px solid rgba(255,255,255,0.14)',
        borderRadius: 14,
        padding: '18px 26px',
        minWidth: 380,
        maxWidth: 540,
        boxShadow: '0 24px 48px -12px rgba(0, 0, 0, 0.45)',
        fontFamily: '"Plus Jakarta Sans", "Inter", sans-serif',
      }}
    >
      <div
        style={{
          height: 3,
          width: `${Math.round(barW * 56)}px`,
          backgroundColor: accent,
          borderRadius: 2,
          marginBottom: 10,
        }}
      />
      <div
        style={{
          fontSize: 28,
          fontWeight: 600,
          letterSpacing: '-0.03em',
          lineHeight: 1.1,
        }}
      >
        {title}
      </div>
      <div
        style={{
          fontSize: 15,
          opacity: 0.72 * subP,
          marginTop: 5,
          transform: `translate3d(0, ${mix(subP, 10, 0)}px, 0)`,
          letterSpacing: '-0.01em',
        }}
      >
        {subtitle}
      </div>
    </div>
  );
};

/* --- 2. Odometer Metric Card --- */
const OdometerMetricCard: React.FC<{
  frame: number;
  enterP: number;
  exitQ: number;
  title: string;
  subtitle: string;
  targetValue: number;
  prefix: string;
  suffix: string;
  accent: string;
  surface: string;
  textColor: string;
}> = ({ frame, enterP, exitQ, title, subtitle, targetValue, prefix, suffix, accent, surface, textColor }) => {
  const countP = settle(frame, 3, 10);
  const currentNum = Math.round(targetValue * countP);
  const y = mix(enterP, 52, 0) - exitQ * 70;
  const scale = mix(enterP, 0.92, 1) * (1 - exitQ * 0.08);
  const opacity = Math.min(1, enterP * 1.5) * (1 - exitQ);

  return (
    <div
      style={{
        transform: `translate3d(0, ${y}px, 0) scale(${scale})`,
        opacity,
        backgroundColor: surface,
        color: textColor,
        border: '1px solid rgba(20,20,19,0.12)',
        borderRadius: 16,
        padding: '22px 28px',
        minWidth: 340,
        boxShadow: '0 24px 48px -12px rgba(0, 0, 0, 0.28)',
        fontFamily: '"Plus Jakarta Sans", "Inter", sans-serif',
      }}
    >
      <div style={{ fontSize: 13, fontWeight: 500, opacity: 0.65, letterSpacing: '-0.01em' }}>
        {title}
      </div>
      <div
        style={{
          fontSize: 48,
          fontWeight: 600,
          letterSpacing: '-0.04em',
          lineHeight: 1.05,
          marginTop: 6,
          fontVariantNumeric: 'tabular-nums',
        }}
      >
        {prefix}
        {currentNum.toLocaleString()}
        {suffix}
      </div>
      <div
        style={{
          height: 5,
          width: '100%',
          backgroundColor: 'rgba(120,118,112,0.18)',
          borderRadius: 999,
          overflow: 'hidden',
          marginTop: 14,
        }}
      >
        <div
          style={{
            height: '100%',
            width: `${Math.round(countP * 100)}%`,
            backgroundColor: accent,
            borderRadius: 999,
          }}
        />
      </div>
      <div style={{ fontSize: 12.5, opacity: 0.62, marginTop: 10 }}>{subtitle}</div>
    </div>
  );
};

/* --- 3. Interactive UI / Terminal Card with SVG Vector Cursor --- */
const UiTerminalCard: React.FC<{
  frame: number;
  fps: number;
  enterP: number;
  exitQ: number;
  title: string;
  commandText: string;
  statusLabel: string;
  accent: string;
  surface: string;
  textColor: string;
}> = ({ frame, fps, enterP, exitQ, title, commandText, statusLabel, accent, surface, textColor }) => {
  const typeStart = 6;
  const charsShown = Math.min(
    commandText.length,
    Math.max(0, Math.floor(((frame - typeStart) / fps) * 28)),
  );
  const cursorMoveP = settle(frame, 18, 8);
  const clickFrame = 30;
  const isClicking = frame >= clickFrame && frame <= clickFrame + 5;
  const doneP = approach(frame, clickFrame + 3, 4);

  const y = mix(enterP, 50, 0) - exitQ * 60;
  const opacity = Math.min(1, enterP * 1.4) * (1 - exitQ);

  return (
    <div
      style={{
        position: 'relative',
        transform: `translate3d(0, ${y}px, 0)`,
        opacity,
        backgroundColor: surface,
        color: textColor,
        border: '1px solid rgba(255,255,255,0.16)',
        borderRadius: 16,
        width: 470,
        padding: 20,
        boxShadow: '0 24px 48px -12px rgba(0, 0, 0, 0.5)',
        fontFamily: '"Plus Jakarta Sans", "Inter", sans-serif',
      }}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          paddingBottom: 12,
          borderBottom: '1px solid rgba(255,255,255,0.1)',
          fontSize: 12.5,
          opacity: 0.75,
        }}
      >
        <span>{title}</span>
        <span style={{ fontFamily: '"JetBrains Mono", monospace', fontSize: 11 }}>CLI</span>
      </div>

      <div
        style={{
          marginTop: 14,
          padding: '12px 14px',
          borderRadius: 10,
          backgroundColor: 'rgba(255,255,255,0.06)',
          fontFamily: '"JetBrains Mono", monospace',
          fontSize: 13.5,
          minHeight: 44,
        }}
      >
        <span style={{ opacity: 0.5, marginRight: 8 }}>$</span>
        <span>{commandText.slice(0, charsShown)}</span>
        <span
          style={{
            display: 'inline-block',
            width: 7,
            height: 15,
            backgroundColor: accent,
            marginLeft: 3,
            verticalAlign: 'middle',
            opacity: Math.floor(frame / 8) % 2 === 0 ? 1 : 0.2,
          }}
        />
      </div>

      <div
        style={{
          marginTop: 14,
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
        }}
      >
        <span style={{ fontSize: 13, opacity: doneP > 0.2 ? 0.9 : 0.35 }}>
          {doneP > 0.2 ? `✓ ${statusLabel}` : 'Ready to run'}
        </span>
        <div
          style={{
            padding: '7px 16px',
            borderRadius: 999,
            backgroundColor: accent,
            color: '#141413',
            fontSize: 12.5,
            fontWeight: 600,
            transform: `scale(${isClicking ? 0.94 : 1})`,
          }}
        >
          {doneP > 0.2 ? 'Complete' : 'Execute'}
        </div>
      </div>

      {/* Live SVG Vector Cursor */}
      <svg
        width="22"
        height="22"
        viewBox="0 0 24 24"
        style={{
          position: 'absolute',
          right: mix(cursorMoveP, 110, 36),
          bottom: mix(cursorMoveP, -18, 12),
          opacity: cursorMoveP > 0.05 ? 1 - exitQ : 0,
          filter: 'drop-shadow(0 4px 8px rgba(0,0,0,0.45))',
        }}
      >
        <path
          d="M3 2 L3 18 L8 13.5 L12 21 L15 19.5 L11 12 L17.5 12 Z"
          fill="#FFFFFF"
          stroke="#141413"
          strokeWidth="1.4"
          strokeLinejoin="round"
        />
      </svg>
    </div>
  );
};

/* --- 4. Kinetic Type Callout (cinetic <Words> staggered rise) --- */
const KineticCallout: React.FC<{
  frame: number;
  exitQ: number;
  text: string;
  accentWord: string;
  accent: string;
  textColor: string;
}> = ({ frame, exitQ, text, accentWord, accent, textColor }) => {
  const words = text.split(/\s+/).filter(Boolean);
  const accentClean = accentWord.trim().toLowerCase();

  return (
    <div
      style={{
        display: 'flex',
        flexWrap: 'wrap',
        justifyContent: 'center',
        gap: '12px 16px',
        maxWidth: 680,
        opacity: 1 - exitQ,
        transform: `translate3d(0, ${-exitQ * 45}px, 0)`,
        fontFamily: '"Plus Jakarta Sans", "Inter", sans-serif',
      }}
    >
      {words.map((word, idx) => {
        const wStart = stagger(idx, 4);
        const wp = approach(frame, wStart, 4.5);
        const clean = word.replace(/[.,!?;:]+$/, '').toLowerCase();
        const isAcc = accentClean.length > 0 && clean === accentClean;

        return (
          <span
            key={idx}
            style={{
              display: 'inline-block',
              overflow: 'hidden',
              paddingBottom: 4,
            }}
          >
            <span
              style={{
                display: 'inline-block',
                fontSize: 54,
                fontWeight: 600,
                letterSpacing: '-0.035em',
                lineHeight: 1.05,
                color: isAcc ? accent : textColor,
                textShadow: '0 8px 28px rgba(0,0,0,0.45)',
                transform: `translate3d(0, ${mix(wp, 56, 0)}px, 0) rotate(${mix(wp, 3, 0)}deg)`,
                opacity: Math.min(1, wp * 1.6),
              }}
            >
              {word}
            </span>
          </span>
        );
      })}
    </div>
  );
};

/* --- 5. Fluted Glass Chromatic Card (haute-motion saas-procedural-gradients inspired) --- */
const FlutedGlassCard: React.FC<{
  frame: number;
  fps: number;
  enterP: number;
  exitQ: number;
  title: string;
  subtitle: string;
  accent: string;
  textColor: string;
}> = ({ frame, fps, enterP, exitQ, title, subtitle, accent, textColor }) => {
  const t = frame / Math.max(1, fps);
  const shiftA = Math.sin(t * 1.4) * 18;
  const shiftB = Math.cos(t * 1.1) * 16;
  const y = mix(enterP, 42, 0) - exitQ * 56;
  const opacity = Math.min(1, enterP * 1.4) * (1 - exitQ);

  return (
    <div
      style={{
        position: 'relative',
        transform: `translate3d(0, ${y}px, 0)`,
        opacity,
        width: 440,
        borderRadius: 18,
        overflow: 'hidden',
        border: '1px solid rgba(255,255,255,0.28)',
        boxShadow: '0 24px 48px -12px rgba(0,0,0,0.45)',
        fontFamily: '"Plus Jakarta Sans", "Inter", sans-serif',
      }}
    >
      {/* Multi-harmonic animated chromatic field */}
      <div
        style={{
          position: 'absolute',
          inset: -24,
          background: `radial-gradient(circle at ${50 + shiftA}% ${35 + shiftB}%, ${accent} 0%, #1C1B29 58%, #0A0A0C 100%)`,
        }}
      />
      {/* Optical fluted glass vertical refraction ribs */}
      <div
        style={{
          position: 'absolute',
          inset: 0,
          backgroundImage:
            'repeating-linear-gradient(90deg, rgba(255,255,255,0.09) 0px, rgba(255,255,255,0.02) 8px, rgba(0,0,0,0.14) 16px)',
          backdropFilter: 'blur(20px)',
        }}
      />
      <div style={{ position: 'relative', zIndex: 2, padding: '26px 30px', color: textColor }}>
        <div
          style={{
            fontSize: 30,
            fontWeight: 600,
            letterSpacing: '-0.03em',
            lineHeight: 1.1,
          }}
        >
          {title}
        </div>
        <div style={{ fontSize: 14.5, opacity: 0.78, marginTop: 8 }}>{subtitle}</div>
      </div>
    </div>
  );
};
