import React, { useEffect, useMemo, useState } from 'react';
import Layout from '@theme/Layout';
import Head from '@docusaurus/Head';
import Link from '@docusaurus/Link';
import catalog from '@site/src/data/skills-index.json';
import { ProviderFilter } from './_ProviderFilter';
import styles from './index.module.css';

type Skill = {
  id: string;
  name: string;
  description: string | null;
  source: string;
  category: string | null;
  license: string | null;
  proprietary?: boolean;
  path: string;
  url: string;
  route: string;
};

type Source = {
  id: string;
  name: string;
  url: string;
  skillCount: number;
  stars: number | null;
};

const skills = catalog.skills as Skill[];
const sources = catalog.sources as Source[];
const sourceById = new Map(sources.map((s) => [s.id, s]));

// Providers ranked by GitHub stars, for the right-hand aside.
const rankedSources = [...sources].sort((a, b) => (b.stars ?? 0) - (a.stars ?? 0));

const SKILLS_SCHEMA = {
  '@context': 'https://schema.org',
  '@type': 'CollectionPage',
  name: 'Skills Library',
  description: 'A searchable catalog of Agent Skills curated from Anthropic, OpenAI, Microsoft, Vercel, and other trusted sources.',
  url: 'https://treq.dev/skills',
  publisher: {
    '@type': 'Organization',
    name: 'Treq',
    url: 'https://treq.dev',
  },
};

function matches(skill: Skill, query: string): boolean {
  if (!query) return true;
  const haystack = `${skill.name} ${skill.description ?? ''} ${skill.category ?? ''}`.toLowerCase();
  return haystack.includes(query.toLowerCase());
}

function formatStars(n: number | null): string {
  if (n === null) return '—';
  if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  return String(n);
}

const iconProps = { width: 14, height: 14, 'aria-hidden': true } as const;

function CrosshairIcon() {
  return (
    <svg {...iconProps} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
      <circle cx="12" cy="12" r="8" />
      <path d="M12 2v4M12 18v4M2 12h4M18 12h4" />
    </svg>
  );
}

function ProfileIcon() {
  return (
    <svg {...iconProps} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
      <circle cx="12" cy="8" r="4" />
      <path d="M4 21a8 8 0 0 1 16 0" />
    </svg>
  );
}

function GitHubIcon() {
  return (
    <svg {...iconProps} viewBox="0 0 16 16" fill="currentColor">
      <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8z" />
    </svg>
  );
}

export default function SkillsPage() {
  const [query, setQuery] = useState('');
  const [selectedProviders, setSelectedProviders] = useState<Set<string>>(new Set());
  const [categoryFilter, setCategoryFilter] = useState('all');

  // Deep-link support: /skills?q=<name> (used by the sitewide search index).
  useEffect(() => {
    const q = new URLSearchParams(window.location.search).get('q');
    if (q) setQuery(q);
  }, []);

  const providerMatch = (skill: Skill) =>
    selectedProviders.size === 0 || selectedProviders.has(skill.source);

  const categories = useMemo(() => {
    const scoped = skills.filter(providerMatch);
    return Array.from(new Set(scoped.map((s) => s.category).filter((c): c is string => !!c))).sort();
  }, [selectedProviders]);

  // Keep the category filter valid when the provider selection changes.
  useEffect(() => {
    if (categoryFilter !== 'all' && !categories.includes(categoryFilter)) {
      setCategoryFilter('all');
    }
  }, [categories, categoryFilter]);

  const filtered = useMemo(() => {
    return skills.filter((s) => {
      if (!providerMatch(s)) return false;
      if (categoryFilter !== 'all' && s.category !== categoryFilter) return false;
      return matches(s, query);
    });
  }, [query, selectedProviders, categoryFilter]);

  return (
    <Layout
      title="Skills Library"
      description="A searchable catalog of Agent Skills curated from Anthropic, OpenAI, Microsoft, Vercel, and other trusted sources."
    >
      <Head>
        <script type="application/ld+json">{JSON.stringify(SKILLS_SCHEMA)}</script>
      </Head>
      <div className={styles.page}>
        <div className={styles.header}>
          <h1 className={styles.title}>Skills Library</h1>
          <p className={styles.subtitle}>
            A searchable catalog of{' '}
            <a href="https://github.com/anthropics/skills" target="_blank" rel="noopener noreferrer">
              Agent Skills
            </a>{' '}
            curated from trusted sources.
          </p>
          <p className={styles.intro}>
            A skill is a folder with a <code>SKILL.md</code> file: a name, a description and instructions, plus
            any scripts or reference files it needs. Claude Code and Codex keep only the description in context,
            and load the full instructions when a task matches it. This library lists {skills.length} skills from{' '}
            {sources.length} GitHub repositories. Each skill page explains when the skill runs and how to install it
            in Claude Code, Codex or Treq, and shows its SKILL.md when the license allows.
          </p>
          <nav className={styles.authors} aria-label="Skills by author">
            <span>Browse by author:</span>
            {rankedSources.filter((s) => s.skillCount > 0).map((s) => (
              <Link key={s.id} to={`/skills/${s.id}`}>
                {s.name} skills
              </Link>
            ))}
          </nav>
        </div>

        <div className={styles.layout}>
          <div className={styles.main}>
            <div className={styles.controls}>
              <input
                type="search"
                className={styles.search}
                placeholder="Search skills by name or description…"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                aria-label="Search skills"
              />
              <div className={styles.filterRow}>
                <ProviderFilter
                  providers={sources}
                  selected={selectedProviders}
                  onChange={setSelectedProviders}
                />
                {categories.length > 0 && (
                  <select
                    className={styles.categorySelect}
                    value={categoryFilter}
                    onChange={(e) => setCategoryFilter(e.target.value)}
                    aria-label="Filter by category"
                  >
                    <option value="all">All categories</option>
                    {categories.map((c) => (
                      <option key={c} value={c}>{c}</option>
                    ))}
                  </select>
                )}
              </div>
            </div>

            <p className={styles.resultCount}>
              {filtered.length} of {skills.length} skills
            </p>

            {filtered.length === 0 ? (
              <p className={styles.empty}>No skills match your search.</p>
            ) : (
              <div className={styles.grid}>
                {filtered.map((skill) => (
                  <Link key={skill.id} to={skill.route} className={styles.card ?? ''}>
                    <div className={styles.cardHead}>
                      <h2 className={styles.cardTitle}>{skill.name}</h2>
                      <span className={styles.sourceBadge} data-source={skill.source}>
                        {sourceById.get(skill.source)?.name ?? skill.source}
                      </span>
                    </div>
                    {skill.proprietary ? (
                      <p className={styles.cardNotice}>
                        Proprietary license — description &amp; preview unavailable. View on GitHub.
                      </p>
                    ) : (
                      <p className={styles.cardDesc}>{skill.description}</p>
                    )}
                    <div className={styles.tags}>
                      {skill.category && <span className={styles.tag}>{skill.category}</span>}
                      {skill.license && <span className={styles.tag}>{skill.license}</span>}
                    </div>
                  </Link>
                ))}
              </div>
            )}
          </div>

          <aside className={styles.aside} aria-label="Source repositories by stars">
            <h2 className={styles.asideTitle}>Source repos</h2>
            <p className={styles.asideSub}>Ranked by GitHub stars</p>
            <ol className={styles.repoList}>
              {rankedSources.map((s) => {
                const active = selectedProviders.has(s.id);
                return (
                  <li key={s.id} className={styles.repoItem}>
                    <label className={active ? styles.repoToggleActive : styles.repoToggle}>
                      <input
                        type="checkbox"
                        className={styles.repoCheckbox}
                        checked={active}
                        onChange={() => {
                          const next = new Set(selectedProviders);
                          if (next.has(s.id)) next.delete(s.id);
                          else next.add(s.id);
                          setSelectedProviders(next);
                        }}
                      />
                      <span className={styles.repoName}>{s.name}</span>
                      <span className={styles.repoStars}>★ {formatStars(s.stars)}</span>
                    </label>
                    <button
                      type="button"
                      className={styles.repoAction}
                      title={`Show only ${s.name} skills`}
                      aria-label={`Show only ${s.name} skills`}
                      onClick={() => setSelectedProviders(new Set([s.id]))}
                    >
                      <CrosshairIcon />
                    </button>
                    {s.skillCount > 0 && (
                      <Link
                        className={styles.repoAction ?? ''}
                        to={`/skills/${s.id}`}
                        title={`${s.name} author page`}
                        aria-label={`${s.name} author page`}
                      >
                        <ProfileIcon />
                      </Link>
                    )}
                    <a
                      className={styles.repoAction}
                      href={s.url}
                      target="_blank"
                      rel="noopener noreferrer"
                      title={`${s.name} on GitHub`}
                      aria-label={`${s.name} on GitHub`}
                    >
                      <GitHubIcon />
                    </a>
                  </li>
                );
              })}
            </ol>
          </aside>
        </div>
      </div>
    </Layout>
  );
}
