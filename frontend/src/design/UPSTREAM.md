# Herkunft des Design-Systems (E03-02)

Dieses Verzeichnis ist eine **Kopie** des Design-Fundaments von [PDFCraft](https://github.com/maltinapro/pdfcraft)
(MIT, Copyright maltinapro). Wegen Zugriff auf GitHub Packages (`read:packages`-Token) wird zunächst die Kopie
genutzt; E03-10 ersetzt sie bevorzugt durch das Paket `@maltinapro/pdfcraft-design`.

| | |
| --- | --- |
| Quelle | `frontend/packages/design/src/` in `maltinapro/pdfcraft` (Paket `@maltinapro/pdfcraft-design` 0.1.0) |
| Gepinnter Commit | [`76a47ac2af1b98b13cd6d3b3f5ba7d7fe6e37aaa`](https://github.com/maltinapro/pdfcraft/tree/76a47ac2af1b98b13cd6d3b3f5ba7d7fe6e37aaa/frontend/packages/design/src) |
| Übernommen am | 15.12.2026 |

## Zuordnung

| Hier | PDFCraft (`frontend/packages/design/src/`) | Änderung |
| --- | --- | --- |
| `tokens.css` | `tokens.css` | unverändert |
| `tokens.test.mjs` | `tokens.test.mjs` | unverändert (Kontrasttest, läuft in `npm test`) |
| `ui.css` | `ui.css` | unverändert |
| `icons.tsx` | `icons.tsx` | unverändert; FediFinance-Icons stehen separat in `src/components/icons.tsx` |
| `ui/*.tsx` | `components/*.tsx` | unverändert (nur Verzeichnisname `ui/` statt `components/`) |
| `index.ts` | `index.ts` | Importpfade `./ui/…` statt `./components/…`, Hinweis auf `tokens.css` |
| `theme.ts`, `theme.test.mjs` | `theme.ts`, `theme.test.mjs` | `THEME_STORAGE_KEY` ist `fedifinance.theme` statt `pdfcraft.theme` |
| – | `wordmark.css` | nicht übernommen (Wortmarke von digitalrechnung.jetzt); die Tokens `--color-wordmark*` bleiben unverändert in `tokens.css` |

Weitere Abweichungen von PDFCraft stehen in [`docs/design.md`](../../../docs/design.md#3-abweichungen-von-pdfcraft).
`npm run design:drift` (E03-10) vergleicht die Dateien mit dem gepinnten Commit. Die Dateien sind von Prettier ausgenommen (`.prettierignore`), damit ein Abgleich mit dem Upstream (E03-10) nur echte
Änderungen zeigt. Änderungen an diesen Dateien gehören zuerst nach PDFCraft.
