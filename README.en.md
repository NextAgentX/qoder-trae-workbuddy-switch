<p align="center">
  <img src="public/icon-transparent.png" alt="Buddy Switch" width="120" />
</p>

<h1 align="center">Buddy Switch</h1>

<p align="center">
  <b>A local workbench for 20 Agent plugins · accounts / quota / sessions / gateway / routing / extensions</b><br />
  “Which agent, which account, how much quota is left” — all in one local panel
</p>

<p align="center">
  <img alt="Platforms" src="https://img.shields.io/badge/Platforms-macOS_%7C_Windows_%7C_Linux-2ea043" />
  <a href="https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest"><img alt="Latest" src="https://img.shields.io/github/v/release/NextAgentX/qoder-trae-workbuddy-switch?label=Latest" /></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/badge/License-PolyForm_Noncommercial-4c8bf5" /></a>
  <a href="https://github.com/NextAgentX/qoder-trae-workbuddy-switch/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/NextAgentX/qoder-trae-workbuddy-switch?style=social" /></a>
</p>

<p align="center">
  <a href="README.md">简体中文</a> ·
  <strong>English</strong>
</p>

A **local-first** multi-agent workbench: it gathers **20 Agent plugins** — 6 account agents (WorkBuddy / Trae / Qoder / Doubao / Loomy / Raccoon) and 14 integration agents (Claude Code / Codex / Gemini and more) — into one place for accounts, quota, sessions, gateway, providers, routing, configuration and extensions. All data stays on your own machine.

|  |  |
| --- | --- |
| 🪪 **20 Agent plugins, one pane** | The 6 account agents each have their own account store and 2API port; the 14 integration agents contribute wiring and usage. Toggle any plugin on the Extensions page — the whole app follows. |
| ✅ **The to-do list writes itself** | Overview ranks “expiring credits / re-login needed / not checked in today / config drift / plugins awaiting permission” by impact × urgency in the action inbox; every item carries an agent badge and jumps straight to its fix. |
| 🔀 **One gateway for supply and routing** | Unified gateway on `127.0.0.1:57892`: 76 built-in provider presets + custom endpoints, namespaced models, keys / model catalog / account pool / request logs with decision explanations; rules, middleware and what-if simulation live on the Routing page. |
| 🧩 **Configuration and extensions beyond accounts** | MCP servers (17-client matrix), Skills (master copy + multi-repo discovery), plugins (7 client CLIs), project config `.buddy/profile.json`, and 14 agents with bind / drift / rollback. |

> **Scope and intended use**
>
> This project is the author's **personal, self-use and learning** work — written to solve their own multi-account, multi-agent friction. **You are welcome to read, fork and improve it, but it comes with no maintenance commitment**: no commercial support, no SLA, and no guarantee of compatibility with any specific client version.
>
> Licensed under **PolyForm Noncommercial 1.0.0**: **personal, noncommercial use only — any commercial use is prohibited** (including internal commercial projects, SaaS / hosted services, resale and bundled distribution). Commercial use requires prior written permission from the author.

> ⚠️ **Unofficial · Noncommercial**: not affiliated with, authorized, sponsored or endorsed by WorkBuddy, CodeBuddy, Trae, Qoder, Doubao, Loomy, Raccoon or their rights holders; **commercial use is not permitted**. It reads and writes local clients' authentication and configuration files, sends automated requests on the schedule you configure, and can forward quota through local ports. Read the **[Disclaimer](docs/policies/DISCLAIMER.en.md)** before use.

## Screenshots

<table>
  <thead>
    <tr><th>Overview (light)</th><th>Overview (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/overview-light.png" alt="Overview, light" /></td>
      <td><img src="docs/images/v4/overview-dark.png" alt="Overview, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Accounts (light)</th><th>Accounts (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/accounts-light.png" alt="Accounts, light" /></td>
      <td><img src="docs/images/v4/accounts-dark.png" alt="Accounts, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Quota (light)</th><th>Quota (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/quota-light.png" alt="Quota, light" /></td>
      <td><img src="docs/images/v4/quota-dark.png" alt="Quota, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Gateway (light)</th><th>Gateway (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/gateway-light.png" alt="Gateway, light" /></td>
      <td><img src="docs/images/v4/gateway-dark.png" alt="Gateway, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Extensions (light)</th><th>Extensions (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/plugins-light.png" alt="Extensions, light" /></td>
      <td><img src="docs/images/v4/plugins-dark.png" alt="Extensions, dark" /></td>
    </tr>
  </tbody>
</table>

<details>
<summary><b>More screenshots (Sessions / Config & Wiring / Providers / Agent bindings / Routing / Automation / Privacy & security / Settings)</b></summary>

<table>
  <thead>
    <tr><th>Sessions (light)</th><th>Sessions (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/sessions-light.png" alt="Sessions, light" /></td>
      <td><img src="docs/images/v4/sessions-dark.png" alt="Sessions, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Config & wiring (light)</th><th>Config & wiring (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/config-light.png" alt="Config and wiring, light" /></td>
      <td><img src="docs/images/v4/config-dark.png" alt="Config and wiring, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Providers (light)</th><th>Providers (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/providers-light.png" alt="Providers, light" /></td>
      <td><img src="docs/images/v4/providers-dark.png" alt="Providers, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Agent bindings (light)</th><th>Agent bindings (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/agent-binding-light.png" alt="Agent bindings, light" /></td>
      <td><img src="docs/images/v4/agent-binding-dark.png" alt="Agent bindings, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Routing (light)</th><th>Routing (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/routing-light.png" alt="Routing, light" /></td>
      <td><img src="docs/images/v4/routing-dark.png" alt="Routing, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Automation (light)</th><th>Automation (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/automation-light.png" alt="Automation, light" /></td>
      <td><img src="docs/images/v4/automation-dark.png" alt="Automation, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Privacy & security (light)</th><th>Privacy & security (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/trust-light.png" alt="Privacy and security, light" /></td>
      <td><img src="docs/images/v4/trust-dark.png" alt="Privacy and security, dark" /></td>
    </tr>
  </tbody>
</table>

<table>
  <thead>
    <tr><th>Settings (light)</th><th>Settings (dark)</th></tr>
  </thead>
  <tbody>
    <tr>
      <td><img src="docs/images/v4/settings-light.png" alt="Settings, light" /></td>
      <td><img src="docs/images/v4/settings-dark.png" alt="Settings, dark" /></td>
    </tr>
  </tbody>
</table>

</details>

> Screenshots are generated by `scripts/gen-readme-shots.mjs` from the demo build (`VITE_DEMO_MODE=1`); all accounts, credits and request records are fictional. Re-run it after a UI redesign.

## The big picture

```mermaid
flowchart TB
    subgraph AG["20 Agent plugins"]
        direction LR
        AC["6 account agents<br/>WorkBuddy · Trae · Qoder<br/>Doubao · Loomy · Raccoon"]
        CL["14 integration agents<br/>Claude Code · Codex · Gemini …"]
    end
    subgraph CORE["Local core · ~/.buddy-switch/"]
        direction LR
        ACC["Account stores<br/>credentials · trash · health"]
        AU["Automation<br/>check-in · keepalive · rotation"]
        QU["Five ledgers<br/>credits · tokens · sessions · gateway · external"]
        SE["Sessions<br/>browse · search · resume"]
        GW["Unified gateway<br/>providers · keys · routing"]
        CF["Config center<br/>MCP · Skills · plugins"]
    end
    subgraph UI["13 destinations"]
        direction LR
        P1["Workspace<br/>Overview · Accounts · Quota · Sessions"]
        P2["Connect<br/>Gateway · Providers · Agent · Routing"]
        P3["Config / Security & extensions<br/>Config & wiring · Automation · Extensions · Privacy & security · Settings"]
    end
    AC --> ACC
    AC --> GW
    CL --> CF
    CL --> GW
    ACC --- AU --- QU
    ACC --- SE
    GW --- QU
    CF --- UI
    ACC --- UI
```

**Three hard rules** across every feature: data stays on this machine; credentials stay on this machine (OS keychain / encrypted at rest); always back up before writing (a failed write rolls back).

## Four forms

| Form | How to get it | Notes |
| --- | --- | --- |
| **Desktop app** | Download from [GitHub Releases](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/releases/latest) | Tauri app; recommended for everyday use |
| **webui** | [CLI bare binary from Releases](docs/guides/LINUX-WEBUI-FALLBACK.md) or build from source (below) | Same frontend bundle as the desktop app, over the local HTTP channel |
| **Docker** | Pull `ghcr.io/nextagentx/buddy-switch` (amd64 / arm64) | Runs the **headless server** (webui + API gateway) — **not** the desktop switcher; see [Docker deployment](docs/guides/DOCKER.md) |
| **Online demo** | [GitHub Pages](https://nextagentx.github.io/qoder-trae-workbuddy-switch/) | Read-only demo; accounts and usage are fictional |

> On Linux, if the desktop “create key” dialog does not respond, use the [local WebUI fallback](docs/guides/LINUX-WEBUI-FALLBACK.md).
>
> No npm package is published yet (`npm i -g` will not find it); use the CLI bare binary from Releases, or build webui from source below.
>
> The Docker form only runs the **server**: capabilities that depend on a graphical client on the same machine (switching client login state, launching clients, tray, companion window) are unavailable in a container (the webui shows them as unavailable / no data).

## Quick start

**Desktop app**: download the installer for your platform from Releases.

| Platform | Asset | Install |
| --- | --- | --- |
| macOS Apple Silicon (arm64) | `BuddySwitch_<version>_aarch64.dmg` | Open the DMG, drag `BuddySwitch.app` into Applications |
| macOS Intel (x86_64) | `BuddySwitch_<version>_x86_64.dmg` | Same |
| Windows x64 | `BuddySwitch_<version>_x64-setup.exe` | Run the installer |
| Linux x64 | `BuddySwitch_<version>_amd64.deb` / `.AppImage` | Install the `.deb`, or make the AppImage executable and run it |

> **Downloaded the wrong thing?** The release assets also include `buddy-switch-cli-*` files — those are the **webui command-line binary** (bare binary), **not installers**. They have no extension and are around 30 MB; they will not open by double-click (the download strips the executable bit). To use one, `chmod +x` it first — see the [local WebUI fallback](docs/guides/LINUX-WEBUI-FALLBACK.md). A desktop installer always ends in `.dmg` / `-setup.exe` / `.deb` / `.AppImage`.

**webui (build from source)**: the frontend is embedded into the server **at compile time** (`rust-embed`), so the order matters.

```bash
npm install
npm run build                                    # 1) frontend → dist/
cargo build --release -p buddy-switch-server     # 2) build the server (embeds dist/)
./target/release/buddy-switch                    # 3) serve and open the browser (127.0.0.1:57890 by default)
```

```bash
buddy-switch              # serve + open the browser
buddy-switch serve        # serve only (--port to change the port)
buddy-switch status       # show the current account in the terminal
buddy-switch version      # version number
```

<details>
<summary><b>macOS: “damaged” / “unverified developer” / no permission when switching</b></summary>

- **“BuddySwitch is damaged and can't be opened”** (Gatekeeper says this for **downloaded, unsigned** apps, not “unverified developer”):
  drag the app into Applications, run `xattr -dr com.apple.quarantine /Applications/BuddySwitch.app`, then open it normally.
  This only removes the “downloaded from the internet” flag; it does not modify the app itself.
- Unverified developer: Control-click the app in Finder → Open, or go to System Settings → Privacy & Security → Open Anyway.
- Switching accounts writes client auth files: grant BuddySwitch access in System Settings → Privacy & Security → App Management (or Full Disk Access), then restart the app. The permission check on the Settings page verifies it at any time.
- For webui, permissions follow the terminal process that started the server.
- **Repeated Keychain prompts on macOS**: the client's (Qoder / CodeBuddy IDE) Safe Storage master key lives in the system keychain; the first read necessarily needs one approval — click “Always Allow”. It is read only once per process (cached, see issue #104).
  If every operation prompts, the app has usually been moved or re-signed: delete the entry in Keychain Access, reopen the client and Buddy Switch, and approve once again.

</details>

## The 20 Agent plugins

**Every agent is a plugin, just with a different feature set.** The Extensions page lays out all 20 cards uniformly: the first 6 provide accounts and 2API, the other 14 provide wiring and usage. Each card carries feature chips (2API / check-in / quota / config / automation / privacy / wiring / usage) and a toggle. Turning a plugin off hides its accounts, filter chips, usage records and bindings across the app — without deleting accounts, config, keys or history.

| Agent | Account scope | 2API port | Login methods | Check-in |
| --- | --- | --- | --- | :---: |
| **WorkBuddy** | `wb-cn` / `wb-global` | `57891` | Browser OAuth · paste credential · local import | ✅ |
| **Trae** | `trae-cn` / `trae-global` | `57894` | Browser OAuth · paste credential · local import | ✅ |
| **Qoder** | `qoder-cn` / `qoder-global` | `57895` | Device code · paste credential · local import | ✅ |
| **Doubao** | `doubao-cn` | `57896` | Browser OAuth · paste credential · local import | ✅ |
| **Loomy** | `loomy-cn` | `57897` | SMS code · local import | — |
| **Raccoon** | `raccoon-cn` | `57898` | OAuth callback · paste credential | — |

The 6 account agents each have their own account store and ledger (WorkBuddy / Trae / Qoder on platform credits and tokens; Doubao / Loomy / Raccoon on external ledgers). `wb-*`, `trae-*` and `qoder-*` never share account stores, config or gateway keys.

**14 integration agents**: Claude Code · Codex · OpenCode · DSH · Kimi · ZCode · CodeBuddy · Gemini · GitHub Copilot · Pi · Grok Build · MiniMax Code · Antigravity · Oh My Pi. They contribute **wiring** and **usage** by default; Kimi / ZCode / Gemini / GitHub Copilot / Pi / MiniMax Code are already wired as 2API upstreams (MiniMax Code also supports daily check-in). The rest are placeholders waiting for an adapter and will not show up as available.

## The 13 destinations

The sidebar groups 12 destinations into 4 groups, plus Settings at the bottom; the “?” in each page header explains what the page is, how to use it and where its boundaries are.

| Group | Destination | In one line |
| --- | --- | --- |
| Workspace | **Overview** | Action inbox + today's status cards + per-agent health + quick actions (daily check-in / route simulation / diagnostic bundle / automation rules / command palette) |
| Workspace | **Accounts** | Agent filter bar, search and state filters, card / table views, multi-select batch actions, import / export, login, set current (liveness check), trash (30 days) |
| Workspace | **Quota** | Tabs Quota / Usage / Cost; a ledger coverage bar shows which ledgers were hit and what was left out; the five ledgers never add up together |
| Workspace | **Sessions** | Local session records from every agent: app filter, group by time / project, reader, resume in terminal, copy resume command, full-text search and batch delete |
| Connect | **Gateway** | 6 sub-views: Overview · Namespaces · Keys · Model catalog · Account pool · Request logs |
| Connect | **Providers** | Supply side: API key / OAuth / local models; 76 built-in presets + custom endpoints; read-only view of agent account pools |
| Connect | **Agent** | Demand side (agent bindings): point local agents' base URL / key / model at a provider namespace; wired / drifted / not wired |
| Connect | **Routing** | Rules · middleware pipeline · route groups · what-if simulation; a draft must pass simulation and replay checks before it can be applied |
| Config | **Config & wiring** | MCP servers · Skills · plugins · general (project config / agent wiring / content library / preset packs) |
| Config | **Automation** | Per-agent scheduled tasks and check-in policies; general: automation rules / notification channels / run history |
| Security & extensions | **Extensions** | 20 unified agent-plugin cards + function plugins; filter by purpose, review permissions before granting third-party plugins |
| Security & extensions | **Privacy & security** | General: privacy mask / audit / diagnostic bundle / egress monitor / sync & remote / dangerous actions; per-agent: permissions & diagnostics / logs / storage & cache |
| Bottom | **Settings** | Appearance (light / dark), compact mode, sidebar collapse, desktop companion window, startup & updates, backup & about |

### The five ledgers behind the Quota page

The Quota page has just **Quota / Usage / Cost** tabs, and the agent filter at the top (All + 20 agent icons) is the single “who” filter shared by all three tabs. The ledger coverage bar lists the ledgers currently hit: **WB credits ledger** (credits), **unified token ledger** (tokens, reference only), **session usage ledger** (USD), **gateway traffic ledger** (tokens / credits), and **external ledger** (Doubao / Loomy / Raccoon's own quota). They come from different sources, so **they are never summed**; blank ≠ 0 (loading shows “…”, not collected shows “—” with a reason).

## How account switching works

```mermaid
flowchart LR
    A["Pick an account"] --> B["Back up current login state"] --> C["Refresh credential"] --> D["Upstream returns 200"] --> E["Write and verify login state"] --> F["Switch confirmed"]
    E -->|failure| G["Restore automatically"]
```

- **Current account is per agent**: each agent / scope keeps its own “current”; setting an account as current only affects its own scope.
- **Liveness first**: credential refresh → upstream 200 → login state verified. Only after all three pass is the default committed; the “switch confirmed” badge means liveness / login state has been verified.
- **Back up before writing**: auth files, Trae login-state snapshots and session overrides all keep a rollback copy first.
- **Verify after writing**: a failed write restores automatically; writes are refused while the client is running, so its in-memory old state cannot overwrite the new one on exit.
- **Deleting is soft**: accounts go to the trash for 30 days, isolated per scope and restorable at any time; only permanent deletion removes credentials and snapshots.
- **Credential health**: refresh successes and revocations are recorded in local `credential_health.json` (SHA-256 fingerprints only, never tokens) and attributed to “external revocation / reuse suspected / unknown”; each account can also “pause automation”.

## The model-quota gateway

It exposes account quota, providers and integration-agent accounts as **compatible endpoints**: OpenAI compatible (`/v1/models`, `/v1/chat/completions`, `/v1/responses`) and Anthropic compatible (`/v1/messages`), both with SSE streaming. It listens on `127.0.0.1` only, and a key is required.

```mermaid
flowchart LR
    C["Local AI tools / CLIs"] --> G["Unified gateway<br/>127.0.0.1:57892"]
    C -.-> W["WorkBuddy gateway :57891"]
    C -.-> T["Trae gateway :57894"]
    C -.-> Q["Qoder gateway :57895"]
    C -.-> E["External-ledger 2API<br/>Doubao :57896 · Loomy :57897 · Raccoon :57898"]
    G --> S["Supply sources<br/>provider namespaces · platform account pools<br/>integration-agent accounts (57910–57929, one port each)"]
```

| Port | Purpose |
| --- | --- |
| `57890` | webui admin panel |
| `57891` / `57894` / `57895` | WorkBuddy / Trae / Qoder dedicated gateways (legacy client compatibility) |
| `57892` | **Unified gateway**: one entry across scopes and providers |
| `57893` | Client session hook (receiver) |
| `57896` / `57897` / `57898` | Doubao / Loomy / Raccoon external-ledger 2API |
| `57910`–`57929` | Upstream 2API ports for integration-agent accounts (one port per account) |

- **Key prefix family**: `sk-uni-` · `sk-wb-` · `sk-trae-` · `sk-qoder-` — one glance tells you which port to use. The plaintext is returned once at creation; only the sha256 plus the first 4 / last 4 characters are stored.
- **Key states and quotas**: revoke · restore · delete (only revoked keys can be deleted). Each key can carry a “limit × reset period” (unit: tokens or requests; period: never / daily / weekly / calendar month) and restrict which accounts it can hit (whole groups selectable). Over limit → 429 `quota_exceeded`; if no account in the allowlist is available → 401 `no_credential`, **never falling back to the whole pool**.
- **Namespaces**: model names are `<namespace>/<model>` — provider namespaces come from the provider id, platform namespaces from the scope (`wb-cn` / `wb-global` / `trae-cn` / …). A bare model name returns 400 and lists available prefixes; the old `:` form still works for legacy clients.
- **Providers**: pick one of **76 built-in presets** or define a custom OpenAI / Anthropic-compatible endpoint; saving creates a `<id>/` namespace. Each card can test connectivity, fetch models, enable / disable, edit or delete (deletion lists affected agent bindings and keys first).
- **Account pool**: picks an account by balance and rate-limit state; exclude unavailable accounts, probe “account × model” rate limits, and revive with one click once recovered.
- **Routing and explainability**: deterministic rules (built-in hard constraints before any rule, first match by order, zero model calls) + middleware pipeline + route groups + what-if simulation. Request logs record the facts of each request; click “Explain” for the decision timeline.
- **Agent bindings (14 managed targets)**: pick a provider and model, then “Apply binding” — writes a managed block and mints a dedicated agent key. External edits show as drift with a diff and a “Re-apply” action; changes take effect on the next new session, and other user config stays untouched.

> Architecture and decisions: [UNIFIED-GATEWAY-ARCH.md](docs/specs/UNIFIED-GATEWAY-ARCH.md) · [GATEWAY-ALL-SOURCES.md](docs/specs/GATEWAY-ALL-SOURCES.md) · client snippets: [guides/GATEWAY-CLIENT-INTEGRATION.md](docs/guides/GATEWAY-CLIENT-INTEGRATION.md)

## Automation

Scheduled tasks support **minute-granularity** times (e.g. `09:37`), multiple times per day, and **random jitter** so actual trigger times spread out instead of firing at the top of the hour. A failed scheduled task retries at most once; every run goes into run history (last 50) and the audit log.

| Side | Tasks |
| --- | --- |
| WorkBuddy (5 kinds) | Auto check-in · auto travel (cat) · activity map report · token keepalive · night-owl claim |
| WorkBuddy (loop) | Auto travel / auto rotation (an independent background loop, not a schedule entry) |
| Trae (2 kinds) | Auto check-in (off by default, opt-in) · JWT auto-refresh (on by default) |
| Qoder (2 kinds) | Auto check-in (off by default, opt-in) · token keepalive (on by default) |
| Doubao | Auto check-in |
| MiniMax Code | Daily check-in |

In general capabilities, **automation rules** allow exactly four actions: send notification, switch default account, pause automation, generate diagnostic bundle. Rules are off by default. **Notification channels** are shared by all agents (`notify.json`, off by default, excluded from diagnostic bundles).

<details>
<summary><b>Auto-rotation policy (WorkBuddy, prevents credit expiry)</b></summary>

A background job sets the default account for **future session starts** to the most urgent one (earliest expiry with credits remaining). It checks, in order: valid account (query succeeded, not expired, has credits) → urgency → whether it is already the target → cooldown → active protection (skip accounts with recent conversations) → minimum remaining credits → debounce.

**Boundary**: it only updates the default for future sessions and never hot-switches the current session — reload the session or restart the CLI. It reads and writes the same backend config as the Accounts and Automation pages, so the two cannot drift.

</details>

## Config & wiring

| Section | What it does |
| --- | --- |
| **MCP servers** | One unified MCP library (`mcp_center.json`) written into each client's native config through a **17-client matrix** (JSON / JSONC / TOML / YAML, in-place edits); discovery and import of unmanaged entries, batch connectivity tests, write-failure ledger with retry |
| **Skills** | Master copy (default `agent-skills/store`, movable to `~/.agents/skills`) + copy / symlink projection to 17 clients; discovery and install from GitHub / GitLab / Gitea / Forgejo / skills.sh, ZIP install, uninstall backups (last 20 kept), repo tokens in the OS keychain |
| **Plugins** | Manage installed / discover / marketplace through 7 client CLIs (Claude Code / Codex / Grok Build / MiniMax Code / OpenClaw / Pi / Antigravity); if a CLI is not on PATH the UI says so, with no degraded read/write |
| **General** | **Project config**: `.buddy/profile.json` inheritance chain + personal override layer `profile.local.json` (safe to commit, no secrets); **Agent wiring**: plan / apply / verify / restore for 14 managed targets, drift details and rollback; **Content library** and **preset packs** |

The 17 clients: Claude · Codex · Gemini · Grok Build · OpenCode · Agy · Copilot · Kimi · CodeBuddy · MiniMax Code · Hermes · DSH · WorkBuddy · Pi · Oh My Pi · ZCode · Qoder CLI.

## Extensions

**Agent plugins**: all 20 shown as unified cards without grouping. **Function plugins**: filter by purpose (platform adapter / client wiring / protocol / middleware / routing engine / wiring / summary export) — built-in ones ship with the app; third-party sidecar plugins must have their permissions reviewed and granted first.

Governance: both platforms and plugins use declarative manifests (`platforms/<id>/manifest.json`, `plugins/<id>/manifest.json`) with per-permission declarations (`readConfig` / `writeConfig` / `switchAccount` / `checkin`). Untrusted plugins never run, hash-pinning mismatches are rejected, and every decision is audited (`plugin_audit.jsonl`). There is no remote plugin marketplace at this stage: plugins come only from what ships in the repo or a local external directory. See the [plugin and platform manifest contribution guide](docs/guides/plugins.md).

## Privacy & security

- **Privacy mask**: `mask` / `warn` / `block` modes, applied before egress; same value → same placeholder (`{{KIND_8位}}`), original values never hit disk; an egress monitor shows hits.
- **Audit**: metadata only, never original values; automation runs, dangerous actions and plugin decisions are all recorded.
- **Diagnostic bundle**: written to a local file only, never uploaded automatically; no plaintext account credentials or raw private values.
- **Credential health**: refresh success / revocation timeline per account with attribution; “pause automation” per account.
- **Dangerous actions**: irreversible operations such as resetting client state or device identity are collected here with a second confirmation and an audit entry.
- **Sync & remote**: GitHub repo / proxy config and sync-boundary policies (local policy config only for now; multi-device sync and remote read-only are not wired to v4 yet, and the page offers no fake toggle).
- **Per-agent sections**: WorkBuddy / Trae permissions & diagnostics, logs, credential health, and WorkBuddy storage & cache cleanup.

## Data and privacy

- Everything lives in `~/.buddy-switch/` on this machine; nothing is uploaded to any third party. UI preferences stay local.
- Account stores and snapshots are encrypted at rest (AES-256-GCM; the `master.key` is restricted to the current user); accounts are split per agent and scope.
- Credentials live in the OS keychain (Windows Credential Manager / macOS Keychain / Linux `secret-tool`, falling back to a user-only-readable file), and never enter backups or diagnostic bundles.
- **Encrypted backup** `.buddy-backup`: PBKDF2-HMAC-SHA256 (600,000 rounds) + AES-256-GCM; import is two-phase (read-only preview → transactional import); supports a migration freeze marker for moving machines.
- Exported backups **exclude tokens by default**; plaintext is written only after an explicit checkbox and a second confirmation, with a warning that the file can be used to sign in.
- Gateway keys store only a sha256 digest and a prefix; local data is never committed, and token patterns are scanned before release.
- Runtime logs stay local and **redact credentials before writing** (token parameters, `Bearer` values, JWTs); kept for 7 days, 4 MiB per part, at most 4 parts per day. Local paths are kept as-is — that is what makes a bug report actionable.

## Development

```mermaid
flowchart TB
    FE["src/ · React 19 + Vite<br/>v4 shell · 13 destinations · src/lib/api dual channel"] --> H["Hosts: Tauri commands | HTTP (axum)"]
    H --> CORE["crates/buddy-switch-core<br/>accounts · auth · providers · config center · agent bindings · sessions"]
    H --> GW["crates/buddy-switch-gateway<br/>WB / Trae / Qoder / unified gateway / supply sources"]
    CORE --> DATA[("~/.buddy-switch/")]
    GW --> DATA
```

```bash
npm install
npm run tauri dev     # desktop development
npm run dev:demo      # frontend-only demo mode
npm run build         # type check + contract / scope / platform / prototype gates + unit tests + vite build
npm run check:api     # API contract check only
npm run test:unit     # full vitest suite
```

```
crates/
  buddy-switch-core/     # accounts, auth, providers, config center, agent bindings, automation, sessions, encryption
  buddy-switch-gateway/  # OpenAI / Anthropic compatible gateways + supply sources (unified / WB / Trae / Qoder)
  buddy-switch-server/   # HTTP server + CLI (axum API + rust-embed embedded frontend)
  buddy-switch-vault/    # SQLCipher decrypt channel (only this crate builds SQLCipher)
src-tauri/               # desktop host (thin Tauri wrappers + tray + gateway hosts)
src/                     # frontend: v4 (shell / pages / features), legacy pages, lib, locales
platforms/               # manifests for the 6 account agents (manifest.json)
plugins/                 # external plugin directory (only examples in the repo)
npm/                     # npm package (not published yet)
```

## Docs

The full index lives in [docs/README.md](docs/README.md) — split by lifecycle: guides / living specs / read-only history / prototype. The ones you will open most:

| Document | What it covers |
| --- | --- |
| [guides/DEVELOPMENT.md](docs/guides/DEVELOPMENT.md) | Requirements, local development, gate list, release process, layout conventions |
| [guides/DOCKER.md](docs/guides/DOCKER.md) | Container deployment: prebuilt image / source build, ports and security, troubleshooting |
| [guides/GATEWAY-CLIENT-INTEGRATION.md](docs/guides/GATEWAY-CLIENT-INTEGRATION.md) | Wiring Codex / Claude Code / other clients to the local gateway |
| [guides/plugins.md](docs/guides/plugins.md) | Adding a new platform / plugin via a declarative manifest |
| [specs/EXTENSION-GUIDE.md](docs/specs/EXTENSION-GUIDE.md) | Living architecture + extension guide: adding API commands / pages / providers / agent plugins |
| [specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md](docs/specs/ITERATION-2026-12-FUNCTIONAL-LOGIC.md) | Functional logic overview: 13 destinations, module logic and state models |
| [specs/UNIFIED-GATEWAY-ARCH.md](docs/specs/UNIFIED-GATEWAY-ARCH.md) | Unified gateway: namespace model and multi-listener compatibility |
| [specs/GATEWAY-ALL-SOURCES.md](docs/specs/GATEWAY-ALL-SOURCES.md) | Four supply sources: providers / platform account pools / external ledgers / integration accounts |
| [specs/AT-REST-ENCRYPTION.md](docs/specs/AT-REST-ENCRYPTION.md) | Credentials encrypted at rest and encrypted backups |
| [specs/](docs/specs/) / [policies/](docs/policies/) | Living architecture and decisions / license and disclaimer |

## Contributing

**This project has grown through contributions**: Qoder, the unified gateway, schedule jitter, multi-agent plugins and the multilingual READMEs all came from issues and pull requests. You do not need to be an expert to help.

| What you can do | Where to start |
| --- | --- |
| 🐞 **Report a bug** (with version + log screenshot) | [Open an issue](https://github.com/NextAgentX/qoder-trae-workbuddy-switch/issues/new) |
| 🧩 **Add a platform / plugin** | Add `platforms/<id>/manifest.json` (or `plugins/<id>/manifest.json`) + one adapter file; see the [plugin and platform manifest contribution guide](docs/guides/plugins.md) |
| 🌍 **Fix translations / add a language** | UI copy lives in `src/locales/domains/*.zh.ts` ↔ `*.en.ts`; corrections to both READMEs are welcome too |
| 📸 **Refresh screenshots** | `node scripts/gen-readme-shots.mjs` re-shoots all 13 pages in light / dark (see the header comment) |
| 🧪 **Add a test** | Many guard tests in this repo were added by contributors; start from the gate list in `docs/guides/DEVELOPMENT.md` |

Full guide (what to work on, PR checklist, code conventions): **[CONTRIBUTING.en.md](CONTRIBUTING.en.md)** ([简体中文](CONTRIBUTING.md)).

## Acknowledgements

- [changexbc/workbuddy-switch](https://github.com/changexbc/workbuddy-switch) — for the WorkBuddy account data format and the multi-account switching approach.
- [Sliverkiss/workbuddy2api](https://github.com/Sliverkiss/workbuddy2api) — for the idea of exposing model quota as an OpenAI-compatible service.

Each project follows its own license. This project is an independent implementation with no affiliation, partnership or endorsement relationship with them; all names and trademarks belong to their respective owners.

## Related projects

- **[NextAgentX/omni-game-studio-codex](https://github.com/NextAgentX/omni-game-studio-codex)** — a **game-development studio plugin for Codex**: 20 skills covering design, engine engineering (Cocos / Unity / Godot / Unreal), art and audio production, QA and release, plus a software-copyright filing pipeline; G1–G5 milestones and document gates push Codex towards a runnable build rather than a paper plan.

These are independent projects in the same ecosystem. There is no affiliation, partnership or endorsement relationship, and each follows its own license.

## Support this project

Buddy Switch is free, open source, and licensed for noncommercial use only. If it saves you a few minutes a day, you can buy the author a drink:

<table>
  <tr>
    <td align="center"><img src="docs/images/donate-wechat.png" alt="WeChat Pay QR code" width="220" /><br /><sub>WeChat Pay</sub></td>
    <td align="center"><img src="docs/images/donate-alipay.jpg" alt="Alipay QR code" width="220" /><br /><sub>Alipay</sub></td>
  </tr>
</table>

Or support via **[Afdian](https://ifdian.net/a/NextAgentX)**.

No money needed either: **starring the repo** helps just as much — it is the main reason this project keeps getting maintained.

> **Donations are unrelated to functionality**: every feature is the same for everyone, and donating **does not unlock, affect or change** any feature or licence. Donations are voluntary gifts: not a purchase, subscription, paid service, commercial licence or support commitment, and they create no consideration of any kind; donating buys no priority response, custom development or extra entitlement. Licensing and terms of use remain governed solely by [LICENSE](./LICENSE) — see [License](#license).

## Disclaimer

Full text in **[docs/policies/DISCLAIMER.en.md](docs/policies/DISCLAIMER.en.md)** ([简体中文](docs/policies/DISCLAIMER.md)), seven sections: unofficial third-party tool; terms of service and compliance; data writes and backups; risks of automated behaviour; API gateway exposure; provided "as is"; restrictions on use (no commercial use, no resale or sharing of quota). Using the project means you have read and agree to them; if not, stop using it and uninstall.

## License

**[PolyForm Noncommercial License 1.0.0](./LICENSE)**: noncommercial use is permitted, **commercial use is not licensed**.

- Full text: [LICENSE](./LICENSE)
- Plain-language summary and FAQ: [docs/policies/LICENSING.en.md](docs/policies/LICENSING.en.md) ([简体中文](docs/policies/LICENSING.md))
- For commercial licensing, contact the author via this repository's Issues.
- **Donations are unrelated to licensing**: they are voluntary gifts, not a purchase, a commercial licence, or any promise of service.
- This is a **personal project**: no commercial support, no SLA, no maintenance commitment. Issues and PRs get a best-effort response, without any guaranteed turnaround.

## Star history

<a href="https://www.star-history.com/?repos=NextAgentX%2Fqoder-trae-workbuddy-switch&type=date&legend=top-left">

 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=NextAgentX/qoder-trae-workbuddy-switch&type=date&legend=top-left" />
 </picture>
</a>