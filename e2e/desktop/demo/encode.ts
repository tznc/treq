/**
 * ffmpeg arguments that turn a raw screen grab into a clip at a constant `fps`
 * that starts at 0. The fps filter, not -fps_mode (ffmpeg 5.1+), so it runs on
 * Ubuntu 22.04's ffmpeg 4.4 in Deploy Web.
 */
export function clipArgs(mkv: string, mp4: string, fps: number): string[] {
  return ["-v", "error", "-y", "-i", mkv, "-vf", `setpts=PTS-STARTPTS,fps=${fps}`,
    "-c:v", "libx264", "-preset", "fast", "-crf", "16", "-pix_fmt", "yuv420p",
    "-movflags", "+faststart", mp4];
}
