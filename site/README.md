# Seismo's website

Live at [seismoapp.vercel.app](https://seismoapp.vercel.app). Static pages, no build step and no dependencies: plain HTML, one stylesheet and three small scripts. Vercel serves this folder as it is (project root: `site`, framework: Other, no build command).

## The concept

The helicorder: the drum recorder of a seismic station, whose day plot shows 24 hours on one sheet, one line per hour. The home page draws a made-up day of CPU use that way; pointing at it shows a loupe and the apps busy at that moment, like Rewind. The navigation reads like recorder channels (CH.1 to CH.4), and the footer is the station's plate. The colours are the app's: paper `#e9e6df`, graphite `#24231f` and one red ink `#b0172d`.

| Path | What it is |
| --- | --- |
| `index.html` | Home: the day plot, the four channels, the rules Seismo keeps |
| `tour/` | Each part of Seismo, drawn with made-up apps and numbers |
| `download/` | The installer and the zip, checksums, the first start |
| `performance/` | The budget and the measured numbers |
| `manual/` | Keys, data locations, startup changes, privacy, removing Seismo, questions |
| `404.html` | Shown for any unknown address |
| `assets/site.css` | Every style, with the colours and fonts as CSS variables |
| `assets/helicorder.js` | The home page's day plot |
| `assets/site.js` | Copy buttons |
| `vercel.json` | Security headers, including the Content-Security-Policy |

## Rules

- Every page starts its `<head>` with `<style>html{background:#e9e6df}</style>`, so it never flashes white.
- The header and footer are the same on every page, apart from the `aria-current` link.
- No inline scripts and no tracking. Fonts come from Google Fonts: Saira, Instrument Sans and IBM Plex Mono.
- Drawings of the app use made-up apps and numbers, never a real PC's.

`scripts/check-site.ps1` checks these rules and every link; CI runs it.

## For a new release

Change the version, the file sizes and the two SHA-256 checksums (from the release's `SHA256SUMS.txt`) in the pages: search the folder for the old version number. The performance numbers are on the home and performance pages.

## Trying it locally

Any static server that serves `index.html` for a folder works, for example `python -m http.server` in this folder. Open the pages at a desktop width and at 375 px.
