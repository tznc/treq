// The doc layout adds one DownloadCTA after Learn and Compare articles. A page
// that renders its own sets `hide_download_cta: true` so it does not get two.
export function showDocDownloadCTA(permalink: string, frontMatter: object): boolean {
  return /^\/(learn|compare)\//.test(permalink) && (frontMatter as {hide_download_cta?: unknown}).hide_download_cta !== true;
}
