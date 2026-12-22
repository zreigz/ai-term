# Releasing ai-term

A pushed tag matching `v*` starts the **Release** workflow. It builds the tagged source on Linux x86_64, Apple Silicon macOS, and Windows x86_64 with stable Rust, the checked-in `Cargo.lock`, and the native release profile.

1. Choose the release commit on `main`. Check that its `Cargo.toml` version matches the intended tag, its lockfile is committed, and the **CI** workflow passed on all three platforms.
2. From that commit, create and push the version tag. The commands below use `0.1.0` as an example.

   ```sh
   git tag -a v0.1.0 -m "Release v0.1.0"
   git push origin v0.1.0
   ```

3. After all three **Package** jobs succeed, **Publish release** computes the archive checksums and creates a GitHub Release with generated notes. For an existing mutable release, it replaces matching assets and publishes the release if it was a draft. [View the Release workflow](https://github.com/zreigz/ai-term/actions/workflows/release.yml).
4. Check the four files under **Assets** for the tag on [GitHub Releases](https://github.com/zreigz/ai-term/releases).

   - `ai-term-linux-x86_64.tar.gz` contains `ai-term`.
   - `ai-term-macos-aarch64.tar.gz` contains `ai-term`.
   - `ai-term-windows-x86_64.zip` contains `ai-term.exe`.
   - `SHA256SUMS` lists the SHA-256 hash of each archive.

To check all downloads together, place the three archives and `SHA256SUMS` in one directory and run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. To retry a failed build or upload for the same tag, re-run the failed jobs from the workflow run.
