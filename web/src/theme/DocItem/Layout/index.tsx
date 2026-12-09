import type React from 'react';
import DocItemLayout from '@theme-original/DocItem/Layout';
import type {Props} from '@theme/DocItem/Layout';
import Head from '@docusaurus/Head';
import {useDoc} from '@docusaurus/plugin-content-docs/client';
import DownloadCTA from '@site/src/components/DownloadCTA';
import {buildDocSchema} from '@site/src/lib/docSchema';

export default function DocItemLayoutWrapper(props: Props): React.ReactElement {
  const {metadata} = useDoc();
  return (
    <>
      <Head>
        <script type="application/ld+json">
          {JSON.stringify(buildDocSchema(metadata))}
        </script>
      </Head>
      <DocItemLayout {...props}>
        {props.children}
        {/^\/(learn|compare)\//.test(metadata.permalink) ? <DownloadCTA /> : null}
      </DocItemLayout>
    </>
  );
}
