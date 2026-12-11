import React from 'react';
import { AbsoluteFill, registerRoot, Composition, useCurrentFrame, useVideoConfig } from 'remotion';
import { Trail } from '@remotion/motion-blur';
import {
  MotionOverlayRenderer,
  type MotionCueSpec,
} from '../../studio-ui/src/motion/MotionOverlayRenderer';

export interface CueCompositionProps {
  cue: MotionCueSpec;
}

const MotionCueScene: React.FC<CueCompositionProps> = ({ cue }) => {
  const frame = useCurrentFrame();
  const { fps, width, height } = useVideoConfig();
  const localSec = frame / Math.max(1, fps);

  const content = (
    <AbsoluteFill style={{ backgroundColor: 'transparent' }}>
      <MotionOverlayRenderer
        cue={cue}
        localSec={localSec}
        fps={fps}
        canvasWidth={width}
        canvasHeight={height}
      />
    </AbsoluteFill>
  );

  if (cue.motion_blur) {
    return (
      <AbsoluteFill style={{ backgroundColor: 'transparent' }}>
        <Trail layers={4} lagInFrames={0.35} trailOpacity={0.45}>
          {content}
        </Trail>
      </AbsoluteFill>
    );
  }

  return content;
};

const defaultCue: MotionCueSpec = {
  id: 'preview',
  preset: 'editorial_lower_third',
  start_sec: 0,
  duration_sec: 3,
  placement: 'Text In Front of Speaker (Unmasked - Layer 4)',
  x_offset: 0,
  y_offset: 0,
  scale: 1,
  motion_blur: true,
  props: {
    title: 'Alex Rivera',
    subtitle: 'Product Architect',
    accent: '#E5DFC5',
    surface: '#141413',
    textColor: '#FBFBF9',
  },
};

export const RemotionRoot: React.FC = () => {
  return (
    <Composition
      id="MotionCueOverlay"
      component={MotionCueScene as React.FC<Record<string, unknown>>}
      durationInFrames={90}
      fps={30}
      width={1080}
      height={1920}
      defaultProps={{ cue: defaultCue }}
      calculateMetadata={({ props }) => {
        const p = props as unknown as {
          cue?: MotionCueSpec;
          width?: number;
          height?: number;
          fps?: number;
        };
        const fps = Number(p.fps) > 0 ? Number(p.fps) : 30;
        const durSec = Math.max(0.2, Number(p.cue?.duration_sec ?? 3));
        return {
          durationInFrames: Math.max(1, Math.ceil(durSec * fps)),
          fps,
          width: Number(p.width) > 0 ? Number(p.width) : 1080,
          height: Number(p.height) > 0 ? Number(p.height) : 1920,
        };
      }}
    />
  );
};

registerRoot(RemotionRoot);
