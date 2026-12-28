# Releasing

1. Set the new version in `Cargo.toml` (`[workspace.package]`) and run `cargo check` so that `Cargo.lock` follows.
2. Add a `## x.y.z` section to `CHANGELOG.md`, and its translation to `CHANGELOG.fr.md`, entry by entry. The first becomes the release notes. After the update, the application shows either one in a popup. An entry that begins with a few words and a colon gets them as its title.
   A new feature with a button also gets a stop in the guided tour, in `app/news/stops.rs`, with the version it comes in.
3. Commit, then push the tag:

   ```powershell
   git tag v0.2.0
   git push origin main v0.2.0
   ```

The [Release workflow](../.github/workflows/release.yml) tests, builds, packages and signs, then publishes the installer and `latest.json` together. Installed copies find the new version at their next start.

## The signing key

Applications only accept installers signed with the private half of `crates/bookmark-app/update-key.pub`. It is the repository secret `UPDATE_SIGNING_KEY`.

**Keep a copy of the private key somewhere safe.** Without it, no installed copy can ever be updated again: people would have to download the next version by hand. To replace a key, first release a version that contains the new public key and is signed with the old private one.

## Package on your computer

```powershell
cargo install cargo-packager --locked --version 0.11.8
cargo build --release -p bookmark-app
cargo packager --release -p bookmark-app
```

The installer is in `dist/`. Without the key it is not signed, which only matters for updates.
