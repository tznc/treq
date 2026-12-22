import {themes as prismThemes} from 'prism-react-renderer';
import type {Config} from '@docusaurus/types';
import type * as Preset from '@docusaurus/preset-classic';
import pkg from '../package.json';
import {DISCORD_INVITE_URL} from './src/discord';

// This runs in Node.js - Don't use client-side code here (browser APIs, JSX...)

const featureFlags = pkg.featureFlags;
const shouldLoadGoogleTag = process.env.DOCUSAURUS_ENABLE_GTAG === 'true';

const config: Config = {
  plugins: [
    require.resolve('./plugins/rawMarkdownPlugin'),
    require.resolve('./plugins/latestReleasePlugin'),
    require.resolve('./plugins/releasesJsonPlugin'),
    require.resolve('./plugins/jsonLdPlugin'),
    require.resolve('./plugins/docDatesPlugin'),
    require.resolve('./plugins/skillsPlugin'),
    require.resolve('./plugins/openLinksPlugin'),
    require.resolve('./plugins/landingScreenshotsPlugin'),
    ...(shouldLoadGoogleTag
      ? [[require.resolve('./plugins/googleTagPlugin'), {trackingID: 'G-V9MPP2ZWZF'}] as [string, object]]
      : []),
    [
      '@docusaurus/plugin-content-docs',
      {
        id: 'learn',
        path: 'learn',
        routeBasePath: 'learn',
        sidebarPath: './sidebarsLearn.ts',
        editUrl: 'https://github.com/tznc/treq/tree/main/web/',
        // Git date of the page's last change, shown on the page and in its JSON-LD.
        showLastUpdateTime: true,
      },
    ],
    [
      '@docusaurus/plugin-content-docs',
      {
        id: 'compare',
        path: 'compare',
        routeBasePath: 'compare',
        sidebarPath: './sidebarsCompare.ts',
        editUrl: 'https://github.com/tznc/treq/tree/main/web/',
        showLastUpdateTime: true,
      },
    ],
    function chunkSplittingPlugin() {
      return {
        name: 'chunk-splitting-plugin',
        configureWebpack(_config: object, isServer: boolean) {
          if (isServer) return {};
          return {
            optimization: {
              splitChunks: {
                chunks: 'all' as const,
                cacheGroups: {
                  // three.js — only loaded on the roadmap page
                  three: {
                    test: /[\\/]node_modules[\\/]three[\\/]/,
                    name: 'chunk-three',
                    chunks: 'all' as const,
                    priority: 40,
                    enforce: true,
                  },
                  // Rough.js — shared between branch-visualizer and vcs-simulator
                  roughjs: {
                    test: /[\\/]node_modules[\\/]roughjs[\\/]/,
                    name: 'chunk-roughjs',
                    chunks: 'all' as const,
                    priority: 40,
                    enforce: true,
                  },
                  // Supabase — only loaded on sign-in/dashboard/auth pages
                  supabase: {
                    test: /[\\/]node_modules[\\/]@supabase[\\/]/,
                    name: 'chunk-supabase',
                    chunks: 'all' as const,
                    priority: 40,
                    enforce: true,
                  },
                  // sql.js — only loaded on demand via SearchDbContext
                  sqljs: {
                    test: /[\\/]node_modules[\\/]sql\.js[\\/]/,
                    name: 'chunk-sqljs',
                    chunks: 'all' as const,
                    priority: 40,
                    enforce: true,
                  },
                },
              },
            },
          };
        },
      };
    },
  ],

  title: 'Treq',
  // The llms.txt summary and the homepage meta description.
  tagline:
    'Treq is a free, open-source desktop app for macOS, Windows and Linux. It runs coding agents in isolated workspaces and rebases stacked PRs when the base moves.',
  favicon: 'img/favicon.svg',

  // Future flags, see https://docusaurus.io/docs/api/docusaurus-config#future
  future: {
    v4: true, // Improve compatibility with the upcoming Docusaurus v4
    faster: true, // Rspack/SWC/lightningcss build pipeline - smaller, faster bundles
  },

  url: 'https://treq.dev',
  baseUrl: '/',

  // One canonical form per URL; /page 301s to /page/ instead of both being indexed.
  trailingSlash: true,

  customFields: {
    featureFlags,
  },

  onBrokenLinks: 'throw',

  // Even if you don't use internationalization, you can use this field to set
  // useful metadata like html lang. For example, if your site is Chinese, you
  // may want to replace "en" with "zh-Hans".
  i18n: {
    defaultLocale: 'en',
    locales: ['en'],
  },

  presets: [
    [
      'classic',
      {
        docs: {
          sidebarPath: './sidebars.ts',
          // Please change this to your repo.
          // Remove this to remove the "edit this page" links.
          editUrl:
            'https://github.com/tznc/treq/tree/main/web/',
        },
        blog: false,
        theme: {
          customCss: ['./src/css/fonts.css', './src/css/custom.css'],
        },
        sitemap: {
          ignorePatterns: [
            // trailingSlash: true makes these routes /login/, so match the folder.
            '/dashboard/**',
            '/login/**',
            '/sign-in/**',
            '/auth/**',
            '/integrations/**',
            '/search/**',
          ],
        },
      } satisfies Preset.Options,
    ],
  ],

  themeConfig: {
    image: 'img/treq-social-card.png',
    colorMode: {
      respectPrefersColorScheme: true,
    },
    navbar: {
      hideOnScroll: false,
      logo: {
        alt: 'Treq Logo',
        src: 'assets/combined-horizontal.png',
      },
      items: [
        {
          type: 'dropdown',
          label: 'Discover',
          position: 'left',
          items: [
            {
              type: 'docSidebar',
              sidebarId: 'learnSidebar',
              docsPluginId: 'learn',
              label: 'Learn',
            },
            {
              to: '/skills',
              label: 'Skills',
            },
            {
              to: '/tools',
              label: 'Tools',
            },
          ],
        },
        {
          type: 'dropdown',
          label: 'Product',
          position: 'left',
          items: [
            {
              type: 'docSidebar',
              sidebarId: 'docsSidebar',
              label: 'Documentation',
            },
            {
              to: '/roadmap',
              label: 'Roadmap',
            },
            {
              to: '/changelog',
              label: 'Changelog',
            },
            {
              type: 'docSidebar',
              sidebarId: 'compareSidebar',
              docsPluginId: 'compare',
              label: 'Compare',
            },
          ],
        },
        {
          to: '/pricing',
          label: 'Pricing',
          position: 'left',
        },

        {
          type: 'search',
          position: 'right',
        },
        {
          type: 'custom-authLinks',
          position: 'right',
        },
        {
          type: 'html',
          position: 'right',
          value:
            '<a href="https://github.com/tznc/treq" target="_blank" rel="noopener noreferrer" class="navbar__link header-github-link" aria-label="GitHub repository"></a>',
        },
      ],
    },
    footer: {
      style: 'light',
      links: [
        {
          title: 'Product',
          items: [
            {
              label: 'Installation',
              to: '/docs/getting-started/installation',
            },
            {
              label: 'Pricing',
              to: '/pricing',
            },
            {
              label: 'Roadmap',
              to: '/roadmap',
            },
            {
              label: 'Changelog',
              to: '/changelog',
            },
          ],
        },
        {
          title: 'Docs',
          items: [
            {
              label: 'Learn',
              to: '/learn',
            },
            {
              label: 'Concepts',
              to: '/learn/concepts',
            },
            {
              label: 'Security and Privacy',
              to: '/docs/security-and-privacy',
            },
            {
              label: 'Skills',
              to: '/skills',
            },
            {
              label: 'Compare',
              to: '/compare',
            },
          ],
        },
        {
          title: 'Company',
          items: [
            {
              label: 'GitHub',
              href: 'https://github.com/tznc/treq',
            },
            {
              label: 'Discussions',
              href: 'https://github.com/tznc/treq/discussions',
            },
            {
              label: 'Discord',
              href: DISCORD_INVITE_URL,
            },
            {
              label: 'Terms of Service',
              to: '/terms',
            },
            {
              label: 'Privacy Policy',
              to: '/privacy',
            },
          ],
        },
      ],
      copyright: `Copyright © ${new Date().getFullYear()} Treq.<br />Treq is licensed under Apache License 2.0.`,
    },
    prism: {
      theme: prismThemes.github,
      darkTheme: prismThemes.dracula,
    },
  } satisfies Preset.ThemeConfig,
};

export default config;
