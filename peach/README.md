# Peach desktop fork

Keep `main` a fast-forward-only mirror of [upstream](https://github.com/oxidezap/client).
Work on `peach`. Merge upstream history, never rebase a published branch. Do not
copy a release tree over the checkout. Keep each feature in its own commit so
we can revert just that change when upstream gains an equivalent.

## Update

From a clean checkout of `peach`:

1. `./peach/sync --check` fetches upstream main, lists new commits and checks
   the merge without changing the working tree. A nonzero result needs inspection.
2. `./peach/sync` merges locally. Resolve conflicts, check the staged diff and
   commit, or use `git merge --abort` during a conflict. Rerere reuses recorded
   resolutions; always inspect them. No command here force-pushes or deploys.
3. Check `git diff --stat upstream/main...HEAD`. Keep packaging and assets here,
   not in upstream workflows. Retain upstream's Cargo.lock unless a local change
   actually needs different dependencies. Follow AGENTS.md and CI for checks.
4. On macOS, build and try a preview. After review, fast-forward the fork mirror
   with `git push origin refs/remotes/upstream/main:refs/heads/main` and publish
   the reviewed branch with `git push -u origin peach`. No push to upstream.

## Mac preview

Use the pinned Rust toolchain, Xcode, CMake and Python 3. Run `./peach/mac debug`
(or `./peach/mac` for release). With uv but no CMake installed, use
`uv run --no-project --with 'cmake>=3.25,<4' -- ./peach/mac debug`.
The printed path is a staged local build, not an installer. It shares the
nightly's identity, profile and daemon. Quit the nightly fully before opening
it; never start a second daemon against the same store. Local signing is not
notarisation. Never commit pairing data, private configuration or transcripts.

The theme uses upstream's theme.json schema; an existing user theme wins.
To try the palette alone, copy peach/theme.json to ~/.config/oxidezap/theme.json
only if absent. Remove that unchanged preview copy to go back.
