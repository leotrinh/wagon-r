# Design Guidelines

## Tone

Quiet, fast, developer-grade. Dark-first, with a full light theme. One accent (emerald) used for primary actions and "running" states.

## Tokens

| Token | Dark | Use |
|---|---|---|
| `--bg` | `#0B0D10` | app background |
| `--surface` | `#14171D` | cards, sidebar |
| `--border` | `#242933` | borders, dividers |
| `--accent` | `#10B981` (hover `#34D399`) | primary buttons, running dots, links |
| `--text` | `#F3F4F6` | main text |
| `--muted` | `#9CA3AF` | secondary text |
| `--warn` | `#F59E0B` | conflicts, notices |
| `--err` | `#EF4444` | errors, Stop All, Kill |

The light theme (`data-theme="light"`) redefines the same tokens; components only use tokens. Monospace (`--mono`) for paths, ports, versions and domains.

## Layout

- App shell: left sidebar (Services, Sites, Logs, Config, Tools, Downloads; footer: theme, EN/VI, Settings, About) + main column.
- Settings is a full page in the style of ChatGPT/Claude settings: its own sidebar (General, Ports, Cloudflare Tunnel), **Back to app** at the top, Esc returns.
- Page head: title + one-line context on the left, actions on the right (primary action last).
- Cards with a `.title` header; tables inside cards; KPI tiles on Services.

## Components & states

- Buttons: `btn`, `btn primary`, `btn sm`, `btn danger`, `btn stopall` (solid red), `icon-btn` (with `aria-label`).
- Status dot: grey stopped, emerald running (glow), red error.
- Toasts for results; `msg warn` / `msg err` blocks inline under a service.
- Dialogs: `.modal-bg > .modal` with `modal-head`; destructive confirmation uses `role="alertdialog"` and focuses Cancel.
- Splash screen: logo, name, tagline, emerald loading bar; fades out when the first snapshot arrives; follows the saved theme.

## Language

English and Vietnamese. Short labels, sentence case. Explain consequences before destructive actions ("Unsaved work in that program will be lost").

## Accessibility

WCAG AA contrast in both themes, visible focus, keyboard reachable controls, `prefers-reduced-motion` respected.
