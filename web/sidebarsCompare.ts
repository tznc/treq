import type {SidebarsConfig} from '@docusaurus/plugin-content-docs';

const sidebars: SidebarsConfig = {
  compareSidebar: [
    {
      type: 'doc',
      id: 'index',
      label: 'Overview',
    },
    'treq-vs-superset',
    'treq-vs-conductor',
    'treq-vs-emdash',
    'treq-vs-claude-squad',
    'treq-vs-graphite-for-ai-teams',
    'treq-vs-orca',
    'treq-vs-t3-code',
    'treq-vs-vibe-kanban',
    'treq-vs-github-stacked-prs',
    'treq-vs-gitbutler',
    'treq-vs-herdr',
    {
      type: 'category',
      label: 'Best Tools',
      items: [
        'claude-code-gui',
        'best-parallel-agent-tools',
        'best-graphite-alternatives',
        'best-git-worktree-managers',
        'sandbox-providers-for-coding-agents',
        'cloud-development-environments',
      ],
    },
    {
      type: 'category',
      label: 'Head-to-Head',
      items: [
        'orca-vs-superset',
        'orca-vs-herdr',
        'conductor-vs-superset',
        'vibe-kanban-vs-claude-squad',
        'graphite-vs-gitbutler',
        'jj-vs-git',
      ],
    },
    {
      type: 'category',
      label: 'Alternatives',
      items: [
        'claude-code-alternatives',
        'codex-alternatives',
        'cursor-alternatives',
        'opencode-alternatives',
        'github-copilot-alternatives',
        'conductor-alternatives',
        'herdr-alternatives',
        'paradev-alternatives',
        'devin-alternatives',
      ],
    },
    {
      type: 'category',
      label: 'Models',
      items: [
        'best-llms-for-coding-agents',
        'claude-vs-gpt-for-coding',
        'claude-vs-gemini-for-coding',
        'best-open-weight-coding-models',
      ],
    },
    {
      type: 'category',
      label: 'Coding Agents',
      items: [
        'best-coding-agent-clis',
        'claude-code-vs-codex-cli',
        'codex-vs-cursor',
        'claude-code-vs-cline',
        'codex-vs-opencode',
        'opencode-vs-cursor',
        'claude-code-vs-gemini-cli',
        'opencode-vs-claude-code',
        'cursor-vs-claude-code',
        'opencode-vs-cline',
        'cline-vs-roo-code',
        'cursor-vs-cline',
        'codex-vs-cline',
        'opencode-vs-goose',
        'opencode-vs-kilo-code',
      ],
    },
  ],
};

export default sidebars;
