# Treq Enhancements for GitHub

A Chrome (Manifest V3) extension that adds **Open in Claude / Codex / Treq**
links to GitHub repository and pull request sidebars, and a prompt on every
code line (file view and pull request diffs) that starts an agent about it.

- Claude: Claude Code on the web with the repository preselected.
- Codex: Codex on the web.
- Treq: `treq://repo/open` on a repository, `treq://pr/open` on a pull request.

Agent buttons (Treq always; Claude and Codex once turned on in the
extension's options) open a composer: type a prompt and send it with
⌘/Ctrl + Enter. Treq starts the agent through
`treq://agent/start?repo=owner/repo&branch=…&prompt=…`, Claude opens Claude
Code on the web, Codex the Codex app (`codex://new`). They appear:

- **Beside a hovered code line** in a file, a pull request diff, a commit or a
  comparison. The prompt starts with the file, line numbers and code of the
  line, or of the selected lines around it (at most 10, eliding the middle).
- **On review threads** (Conversation and Files tabs): address the thread,
  quoting its line, code, comments and suggested change.
- **On a failed Actions job**: fix it, on the run's branch, with how to read
  its log.
- **Ask about this PR**, in the sidebar: the title and description lead.
- **On Markdown code blocks** (READMEs, issues, comments).

The composer's agent can be switched; it opens with the last one used, and
an unsent draft stays until it is sent.

## Develop

```bash
npm install
npm test
npm run build
```

Load it from `chrome://extensions` → Developer mode → **Load unpacked** → this folder.
