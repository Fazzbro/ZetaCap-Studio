import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { bundle } from '@remotion/bundler';
import { renderFrames, selectComposition } from '@remotion/renderer';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function parseArgs(argv) {
  const out = {};
  for (let i = 0; i < argv.length; i++) {
    const k = argv[i];
    if (k.startsWith('--') && i + 1 < argv.length) {
      out[k.slice(2)] = argv[++i];
    }
  }
  return out;
}

const args = parseArgs(process.argv.slice(2));
const cueJsonPath = args['cue-json'];
const outDir = args['out-dir'];
const width = Number(args.width || 1080);
const height = Number(args.height || 1920);
const fps = Number(args.fps || 30);

if (!cueJsonPath || !outDir) {
  console.error('Usage: node render-cue.mjs --cue-json <file> --out-dir <dir> --width W --height H --fps F');
  process.exit(2);
}

const cue = JSON.parse(fs.readFileSync(cueJsonPath, 'utf8'));
fs.mkdirSync(outDir, { recursive: true });

const entryPoint = path.join(__dirname, 'src', 'index.tsx');
const bundleDir = path.join(__dirname, '.remotion-bundle');

const serveUrl = await bundle({
  entryPoint,
  outDir: bundleDir,
  onProgress: () => {},
});

const inputProps = { cue, width, height, fps };
const composition = await selectComposition({
  serveUrl,
  id: 'MotionCueOverlay',
  inputProps,
});

await renderFrames({
  composition,
  serveUrl,
  outputDir: outDir,
  inputProps,
  imageFormat: 'png',
  pixelFormat: 'rgba',
  transparent: true,
  numberOfGifLoops: null,
  everyNthFrame: 1,
  onFrameUpdate: () => {},
});

// Write completion marker
fs.writeFileSync(
  path.join(outDir, '_manifest.json'),
  JSON.stringify({
    frames: composition.durationInFrames,
    fps,
    width,
    height,
  }),
);
console.log(`BAKED_FRAMES:${composition.durationInFrames}`);
