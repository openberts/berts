# Packaging

What the program is packaged with rather than read as data: a folder per
game of what the operating system wants, such as icons, built by each game's
`logo/build.sh` in [`assets-src/`](../assets-src), and
[`PLAYING.txt`](PLAYING.txt), which tells people who download a build how to
start.

## Making a release

1. Set the new version in [`client`](../crates/client)'s `Cargo.toml`, run `cargo check` to put it
   in `Cargo.lock` too, and merge that.
2. Tag the merged commit with the version after a `v`, and push the tag.
3. The [release workflow](../.github/workflows/release.yml) builds the archives
   and drafts a release with them. Try one, edit the notes and publish it.

[`tools/package.py`](../tools/package.py) makes the archives. Running the
workflow by hand builds them without a release, which is how to check a change
to the packaging before merging it.
