# Skills

Root skills cover workspace-wide work only:

- `workspace-orchestration`: selected lanes, commands, boundaries, and when to
  load app-local skills.
- `api-contract`: auth, error, DTO, and environment consistency across clients.
- `cross-client-testing`: verification matrix and failure triage.
- `loading-and-empty-states`: the states of every screen that fetches data.
- `search-indexing-policy`: what search engines may list of the web app and the API.
  `robots-txt` has the syntax it points to.
- Matt Pocock's planning and engineering skills (`setup-matt-pocock-skills`,
  `wayfinder`, `grill-with-docs`, `grilling`, `grill-me`, `domain-modeling`,
  `to-spec`, `to-tickets`, `triage`, `implement`, `tdd`, `code-review`,
  `codebase-design`, `pr`, `prototype`, `research`, `ask-matt`): how work is
  planned, recorded and built across the workspace. See `AGENTS.md`. Each app
  ships the same set, so an app keeps them when it's used on its own.

Platform skills live under each app:

<!-- smokeforge:anchor workspace-skills -->

Do not copy app-specific skill payloads into the root. The root
`skills-lock.json` records only workspace-level skills.

## Adding or updating skills

Install extra skills with the skills CLI from the directory that owns them (the
root for workspace skills, `apps/<app>` for app skills), for example:

```bash
npx skills add mattpocock/skills -s <skill> -a claude-code --copy -y
```

The skills CLI rewrites `skills-lock.json` in its own format: it sorts keys,
records local entries as `"source": "./smokeforge-registry"`, and adds
`computedHash` to entries it installs. smokeforge does not read those fields,
so this is safe. If a smokeforge overlay recorded `skills-lock.json` (for
example the API's `cache:redis` or `queue:rabbitmq`), `smokeforge doctor`
reports the file as drifted afterwards, and `smokeforge add` needs `--force`.
Run `smokeforge add` before installing skills by hand, or commit the
skills CLI change first and pass `--force`.
