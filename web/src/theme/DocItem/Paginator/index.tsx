import type {ReactNode} from 'react';
import DocItemPaginator from '@theme-original/DocItem/Paginator';
import {useDoc} from '@docusaurus/plugin-content-docs/client';
import DownloadCTA from '@site/src/components/DownloadCTA';
import {showDocDownloadCTA} from '@site/src/lib/docCta';

// The download CTA sits after the article and before pagination, outside the
// .markdown body so prose link styles do not restyle its buttons.
export default function DocItemPaginatorWrapper(): ReactNode {
  const {metadata, frontMatter} = useDoc();
  return (
    <>
      {showDocDownloadCTA(metadata.permalink, frontMatter) ? (
        <DownloadCTA location="doc_cta" pagePath={metadata.permalink} />
      ) : null}
      <DocItemPaginator />
    </>
  );
}
