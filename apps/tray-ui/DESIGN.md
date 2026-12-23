# SyncSafeVault Desktop — Design System (`Archival Swiss Vault`)

## Aesthetic Direction
Calm Swiss editorial archival workspace for zero-cloud, zero-network local file protection. Built to reassure writers, designers, and Obsidian/WPS/Notion users that every draft, vault, and timeline is quietly safeguarded on disk without ever touching an external server.

## Strict Anti-Slop Bans
- NEVER use Inter, Roboto, or Arial as the primary display/UI font.
- NEVER use pure black `#000000` or glossy neon gradients.
- NEVER use purple, violet, indigo, or flashy dashboard clichés.
- NEVER use emojis as UI icons; use crisp 1.5px stroke monochrome SVG icons only.
- NEVER load external CDN fonts or remote assets (100% offline zero-network bundle).
- Keep ONE primary accent color (`Archival Teal`) across the entire interface.

## Color Tokens

### Light Mode (Default — Warm Stone Editorial)
- Canvas Background: `#F6F5F0` (warm archival stone paper)
- Panel Surface: `#FFFFFF` (crisp cotton sheet)
- Elevated Surface / Secondary Track: `#ECEAE2` (linen tint)
- Subtle Row Hover: `#F1EFE8`
- Hairline Border: `#DDD9CE`
- Strong Border: `#C5BFAF`
- Text Primary: `#1C1917` (warm archival charcoal)
- Text Secondary: `#44403C`
- Text Muted: `#57534E`
- Primary Accent (Archival Teal): `#0D9488` (hover `#0F766E`, soft tint `rgba(13, 148, 136, 0.10)`)
- Semantic Warning (Conflict Amber): `#B45309` (soft tint `rgba(217, 119, 6, 0.11)`)
- Semantic Danger (Corrupt / Alert Rose): `#B91C1C` (soft tint `rgba(220, 38, 38, 0.10)`)

### Dark Mode
- Canvas Background: `#10141B` (archival slate night)
- Panel Surface: `#171D27`
- Elevated Surface: `#1F2735`
- Subtle Row Hover: `#242D3D`
- Hairline Border: `#293345`
- Strong Border: `#39465E`
- Text Primary: `#F3F4F6`
- Text Secondary: `#D1D5DB`
- Text Muted: `#9CA3AF`
- Primary Accent (Archival Teal): `#14B8A6` (hover `#2DD4BF`, soft tint `rgba(20, 184, 166, 0.15)`)
- Semantic Warning (Amber): `#D97706`
- Semantic Danger (Rose): `#DC2626`

## Typography
- Primary UI Font: `DM Sans`, sans-serif (bundled local variable `.woff2`, zero CDN requests)
- Monospace Data Font: `JetBrains Mono`, ui-monospace, monospace (bundled local variable `.woff2`, `font-variant-numeric: tabular-nums`)
- Scale:
  - Page Title: `23px` / `600` / `-0.025em`
  - Section Heading: `14px` / `600` / `-0.01em`
  - Metric Figure: `24px` / `600` / `tabular-nums` (monospace)
  - Body Copy: `13.5px` / `400` / `1.5`
  - Path / BLAKE3 Prefix / Size: `12px` / `450` monospace

## Geometry, Spacing & Elevation
- Base Unit: `4px` (`12px` inner gap, `18px` card padding, `20px` grid gutter, `28px` page inset)
- Sidebar Width: `224px` fixed left archival rail
- Top Bar Height: `58px`
- Radii:
  - Cards & Panels: `12px`
  - Inputs & Buttons: `9px`
  - Switches & Status Chips: `999px` (tactile pill geometry)
- Elevation: Quiet `1px` borders with an ultra-subtle paper lift (`0 1px 2px rgba(28, 25, 23, 0.04)` in light mode); flat borders in dark mode.

## Core Components
- **Local App Discovery Card**: Clean editorial row/card showing app icon badge, category chip, `Installed` / `Monitoring` / `Paused` pill, expandable candidate paths (e.g., multiple Obsidian vaults with individual switches), size/count metadata in tabular mono, and a smooth `999px` Archival Teal toggle switch.
- **Zero-Network Shield Pill**: Quiet persistent badge in top bar verifying zero outbound network entitlements.
- **Conflict Quarantine Split Diff**: Side-by-side local vs. incoming archival comparison with clear `Keep Local`, `Keep Incoming`, and `Preview 3-Way Merge` controls.
- **Bulk Restore Action Footer**: Sticky bottom summary strip displaying selected item count, total bytes, free disk space, and `Dry-Run Preview` / `Restore Selected`.
- **Accessibility**: Minimum `4.5:1` contrast on text in both Warm Stone light and slate dark themes, `2px` Archival Teal focus ring, keyboard-operable pill switches (`role="switch"` + `aria-checked`), `prefers-reduced-motion` support.

## Multi-Theme Modes (5 Modes)
1. **Follow System (`system`)**: Automatically tracks OS `prefers-color-scheme` (`light` / `dark`) via live `matchMedia` listener.
2. **Warm Stone (`light`, default)**: Canvas `#F6F5F0` · Panel `#FFFFFF` · Elevated `#ECEAE2` · Accent `#0D9488` (Archival Teal).
3. **Archival Slate (`dark`)**: Canvas `#10141B` · Panel `#171D27` · Elevated `#1F2735` · Accent `#14B8A6` (`#052220` ink on primary buttons).
4. **Manuscript Sepia (`sepia`)**: Archival parchment — Canvas `#F4ECD8` · Panel `#FBF7EC` · Elevated `#E9DFC6` · Border `#D6C8A8` · Text `#261E16` · Accent `#0F6B5B` · Warn `#9A4A06` · Danger `#A61C1C`.
5. **Evergreen Night (`forest`)**: Calming botanical night — Canvas `#0E1514` · Panel `#15201E` · Elevated `#1D2B28` · Border `#2B3F3B` · Text `#EDF5F2` · Accent `#2DD4BF` (`#05221F` ink on primary buttons) · Warn `#FBBF24` · Danger `#F87171`.
