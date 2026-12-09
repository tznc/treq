import type React from 'react';
import DocItemLayout from '@theme-original/DocItem/Layout';
import type {Props} from '@theme/DocItem/Layout';
import Head from '@docusaurus/Head';
import {useDoc} from '@docusaurus/plugin-content-docs/client';
import {usePluginData} from '@docusaurus/useGlobalData';
import DownloadCTA from '@site/src/components/DownloadCTA';
import {buildDocSchema} from '@site/src/lib/docSchema';
import {showDocDownloadCTA} from '@site/src/lib/docCta';

export default function DocItemLayoutWrapper(props: Props): React.ReactElement {
  const {metadata, frontMatter} = useDoc();
  const createdAt = (usePluginData('doc-dates-plugin') as Record<string, number> | undefined)?.[
    metadata.source.replace('@site/', '')
  ];
  return (
    <>
      <Head>
        <script type="application/ld+json">
          {JSON.stringify(buildDocSchema({...metadata, createdAt}))}
        </script>
      </Head>
      <DocItemLayout {...props}>
        {props.children}
        {showDocDownloadCTA(metadata.permalink, frontMatter) ? (
          <DownloadCTA location="doc_cta" pagePath={metadata.permalink} />
        ) : null}
      </DocItemLayout>
    </>
  );
}
