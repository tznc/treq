# Demo video

The landing page's demo video, written in [Remotion](https://www.remotion.dev).
Its scenes play clips of the real app in use, recorded by
`e2e/desktop/demo/record.ts`: the real pointer clicks and types while ffmpeg
grabs the screen. Nothing is filmed or drawn by hand, so rebuild it whenever the
UI changes:

```sh
mise run demo   # builds the e2e app, records the clips, renders the video
```

By hand, with ffmpeg and xdotool (Linux, under `xvfb-run`): `npm run demo` in
`e2e/desktop` writes `public/clips/`, then `npm ci && npm run build` here.

Each clip is an MP4 and a JSON track: the pointer's path, its clicks, and the
parts of the window to zoom onto. The video draws the pointer and click ripples
from the track and eases its camera onto each zoom. `npm run build` stages the
site's fonts and logo into `public/`, renders a 4K master (`out/demo-4k.mp4`),
then writes the 1440p `web/static/video/demo.mp4` and `demo-poster.jpg` (both
gitignored). Deploy Web runs it and ships them with the landing screenshots.

## Edit

- `e2e/desktop/demo/record.ts`: what each clip does, and where it zooms.
- `src/timeline.ts`: scene order and length. A clip plays faster to fit its
  scene, never slower.
- `src/Demo.tsx`: each clip scene's copy, and the cuts.

`npm run studio` previews it; `npm test` at the repository root checks the timeline, that every clip
is recorded, and the pointer and camera math; `npm run typecheck` runs tsc.
