import type {ReactNode} from 'react';
import Link from '@docusaurus/Link';
import {DownloadButton} from '@site/src/components/DownloadLinks';
import styles from './styles.module.css';

export default function DownloadCTA({
  title = 'Run parallel agents with Treq',
  location = 'cta',
  pagePath,
}: {
  title?: string;
  location?: string;
  // Sent as page_path on download_cta_click so clicks can be split by page.
  pagePath?: string | undefined;
}): ReactNode {
  return (
    <aside className={styles.cta}>
      <p className={styles.title}>{title}</p>
      <p className={styles.body}>
        Free, open source desktop app for Claude, Codex, Cursor, Copilot, Devin, and Gemini workspaces.
        macOS, Windows, and Linux.
      </p>
      <div className={styles.actions}>
        <DownloadButton
          location={location}
          params={pagePath ? {page_path: pagePath} : undefined}
          className="button button--primary"
        />
        <Link className="button button--secondary" to="/pricing">
          See pricing
        </Link>
      </div>
    </aside>
  );
}
