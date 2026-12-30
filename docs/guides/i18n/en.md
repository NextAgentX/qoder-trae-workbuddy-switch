# WorkBuddy Switch Multilingual User Guide (English)

> Baseline: 2026-12-30 · Applies to `next_version` dual-upstream fusion UI and backend contracts

## 1. Interface Language and 8 Locales

The WorkBuddy Switch interface supports eight languages: Simplified Chinese (`zh`), Traditional Chinese (`zh-TW`), English (`en`), German (`de`), Japanese (`ja`), Korean (`ko`), Russian (`ru`), and Turkish (`tr`).

Open **Settings** and find the **Interface language** row. Alongside the quick **简体中文** and **English** buttons, an eight-language selector (`FusionLanguageSwitcher`) is available. A switch applies immediately to the current window and performs two writes:
1. Updates `localStorage` (key `buddy-switch.language`) so the first paint of the next launch renders synchronously in the chosen language without flashing;
2. Saves `app_prefs.language` in the backend preferences. The backend normalizer accepts only `""` (unset) or one of the eight whitelisted locale codes; any other string is rejected back to `""`. On startup and across windows, `applyBackendLocale` reads `app_prefs.language` back for a one-time reconciliation.

**Honest translation coverage disclosure**: There are **413 core keys**, and they are 100% genuinely translated in all eight languages (verified against copy-paste English, placeholder drift, and wrong-script substitution). Of the remaining **4,325 non-core extension keys**, full translations exist in `zh` and `en`. The other six locale packs lazily load the 413 core keys (approximately **8.7%** of all 4,738 keys); when an untranslated non-core key is requested, the UI gracefully falls back to the base English string rather than rendering a blank label or raw key ID. `scripts/check-i18n-parity.cjs` enforces core coverage and writes exact per-language coverage into `target/agent-coord/wave8/i18n-coverage-report.json`.

## 2. Data Directory and Isolated Runs

The desktop data directory defaults to `.buddy-switch/` inside the user's home directory. For CLI previews and automated scripts, set `BUDDY_SWITCH_HOME` to a dedicated sandbox directory so runs never touch live account databases. Rehearsal and test tools must never write directly into a live `.buddy-switch` directory.

## 3. Two-Stage Confirmation for Configuration Writes and Mode Switches

Fusion configuration transactions (`fusion_exec_config_apply`) and direct/proxy mode switches (`fusion_exec_mode_switch`) use a **two-stage safety flow**:
- Before confirmation (or if local precheck fails), the execution endpoint is called **zero times**;
- Only after explicit confirmation does the request carry `confirm: true`; the backend itself refuses to write unless `confirm` is `Some(true)`;
- Per decision **D75**, remote `configUrl` bulk-overwrite imports are rejected. Only local structured JSON validated by shape prechecks and canonical path-root whitelists can be written transactionally, with symlink protection and rollback journals.

## 4. Encrypted Backups and Restore Rehearsal (`.buddy-backup`)

Encrypted backup envelopes use PBKDF2-HMAC-SHA256 (default **600,000** iterations) and AES-256-GCM authenticated encryption. Associated data (AAD) binds the public header fields (`version`, `iterations`, `salt`), so altering any header parameter causes GCM tag verification to fail. Plaintext is capped at 16 MiB and the envelope container at 32 MiB.

Always rehearse restoration into a separate temporary directory and verify every restored file's SHA-256 before applying changes to a live directory. Use `scripts/rehearse-config-backup.py` for a reproducible zero-write rehearsal against a read-only source: plaintext temporary bundles are deleted in a `finally` block, and the rehearsal password is protected with Windows DPAPI (never written in plaintext). Wrong passwords or tampered ciphertexts are always rejected—never guessed around.

## 5. CLI Help Zero Side Effects and `--json` Contracts

The lightweight `buddy-switch` binary (`crates/buddy-switch-cli`) performs its help precheck before any business dispatch: `-h` or `--help` anywhere in the arguments prints usage text and exits with code `0` without creating files, opening databases, binding listening sockets, or spawning background processes. Running `buddy-switch cli-contract-manifest` prints the full static command-tree JSON. `gateway-key` exposes all **29 canonical upstream subgroups** (plus the aliases `group` and `masking`, 31 accepted keywords total), each supporting `--help` and structured `--json` contract output. Mutating commands not wired to the host runtime fail closed with exit code `2` instead of pretending to succeed.

## 6. Troubleshooting

- **Some less-used pages still show English after switching**: That is the expected fallback for non-core extension keys; core controls, dialogs, and security warnings are genuinely localized.
- **Language resets after restart**: Check whether another client overwrote `app_prefs.language` with `""`. If the toast reports that backend persistence failed, the choice still applies to the current window session.
