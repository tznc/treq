# Demo video

The landing page's demo video, written in [Remotion](https://www.remotion.dev)
and rendered from the same screenshots as the rest of the landing page. Nothing
here is filmed or drawn by hand: rebuild it whenever the UI changes.

## Build

```sh
# From the repository root: builds the e2e app, captures the landing
# screenshots, then renders the video.
mise run demo
```

Or by hand, once `npm run landing` in `e2e/desktop` has written
`web/static/img/landing/`:

```sh
node web/scripts/stage-landing-screenshots.mjs   # stages the committed hero
cd web/demo
npm ci
npm run build
```

`npm run build` checks every asset is present, renders a 4K master
(`out/demo-4k.mp4`, so the 2x screenshots stay sharp), then writes the 1440p
`web/static/video/demo.mp4` the site serves and `demo-poster.jpg` (both
gitignored). The
Deploy Web workflow runs it after the landing capture and ships the files with
the screenshots.

## Edit

- `src/timeline.ts`: scene order, length in frames, and the screenshots each
  scene shows (paths under `web/static`, the Remotion public dir).
- `src/Demo.tsx`: the on-screen copy for each screenshot scene and the cuts.
- `src/scenes/`, `src/components/`: the layouts and motion.

`npm run studio` previews it in the browser. `npm test` checks the timeline
adds up and that every screenshot comes from the landing capture;
`npm run typecheck` runs tsc.
