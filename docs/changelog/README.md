# Release notes

The source of gitgud's notes: the app's What's new tab, the update popup, the GitHub releases and the
website's Changelog all read these files (plan: `docs/channels.md`).

- `next.md`: the next release's notes, written as work lands. The first plain paragraph is the
  summary (the update popup's text); then `## Highlights` with `###` per feature, images welcome.
  `pnpm release <version>` renames it to `<version>.md` and dates it.
- `<version>.md`: a released version's notes. Images go in `media/<version>/` and are linked
  relatively (`![Channels](media/0.10.0/channels.png)`).
- `dev/next.md`: the next dev build's notes, a short list. `pnpm dev-build` drafts it from the
  commit subjects when it's missing, then stops so it can be edited; the next run renames it to
  `dev/<version>.md`.

Front matter (`date`, and `built` for dev builds) is written by the scripts.
