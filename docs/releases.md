# Releases and updates

## Make a release

1. Set the new `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and add the section `## <version>` to `CHANGELOG.md`. Versions have three numbers and only grow.
2. Merge that into `main` through a pull request, which runs the tests. The release workflow does not run them again.
3. Tag the merged commit and push the tag:

   ```
   git tag v0.2.0
   git push origin v0.2.0
   ```

4. `release.yml` builds the installer, signs it and publishes the release. Installed copies find it within about a day.

While the app is in beta, only the title of the release says so. Do not mark one as a pre-release: GitHub leaves those out of the latest release, where installed copies look.

The workflow stops before publishing when the version in `Cargo.toml` differs from the tag, when the changelog has no section for it, or when the app does not know the key.

**A bad release:** publish a newer version with the fix. Deleting the release only stops new downloads, because nothing goes back to an older version.

## What is signed

A release has two files:

- `DeskHub-<version>-setup.exe`
- `update.signed`: an Ed25519 signature in base64, a line break, and the manifest it covers. The manifest is JSON with the version, file name, size and SHA-256 of the installer, and the notes.

The app reads `update.signed` from the latest release (`crates/hub-update`). It refuses a manifest without a valid signature, a version that is not newer, another file name and a size over 200 MB. It downloads the installer to a folder of its own, locks the file, checks size and SHA-256, and starts it while it is still locked.

This protects against changed files, also on GitHub itself. It does not protect against someone who has the key, or against a program that already runs as the user.

The installer has no Windows code signature, so SmartScreen can warn about a copy that was downloaded with a browser.

## The key

- **Public:** `crates/hub-update/keys/release.pem`, compiled into the app.
- **Private:** the secret `UPDATE_SIGNING_KEY` of the GitHub environment `release`, which only tags that start with `v` can use. GitHub never shows it again, so the maintainer keeps a copy outside the repository.

Whoever has the private key and can publish in the repository can update every installed copy. Without it no installed copy takes an update, and users have to install the next version by hand.

### Replace the key

Installed copies trust only the keys that they were built with, so the new key needs one release signed with the old one:

1. Make a new pair. These commands are for Git Bash, because PowerShell has no `<`:

   ```
   openssl genpkey -algorithm ed25519 -out new-key.pem
   openssl pkey -in new-key.pem -pubout -out crates/hub-update/keys/next.pem
   ```

2. Add `include_str!("../keys/next.pem")` to `KEYS` in `crates/hub-update/src/lib.rs`.
3. Make a release. The old key still signs it.
4. Put the new key in the secret: `gh secret set UPDATE_SIGNING_KEY --env release < new-key.pem`
5. Later, remove the old key from `KEYS` and from the folder. Copies that skipped the release of step 3 then have to be updated by hand, so wait as long as possible.

**If the key leaked:** do steps 1 to 5 at once, with the old key removed in the release of step 3. Until a copy has that release, it still trusts the leaked key. Delete the secret and check the releases and the access to the repository first.

**If the key is lost:** GitHub still has it in the secret, so releases go on. Replace it as above.

## Try an update locally

Addresses and keys can only be changed while compiling, never on an installed copy. Use a test key and other values for `Id` and `DataName` of `installer/hub.iss` (`/DId=... /DDataName=...`), so your own installation, data and helper are not touched:

1. Make a test pair as above, outside the repository.
2. Build with `HUB_UPDATE_KEY` set to the text of the public key and `HUB_UPDATE_URL` to `http://127.0.0.1:<port>`, once for each of the two versions.
3. Sign the newer one: `HUB_KEYS=<folder with the public key> scripts/sign-release.sh <version> <folder> < test-key.pem`
4. Serve `update.signed` at `/latest/download/` and the installer at `/download/v<version>/`.
5. Install the older one, then run `hub-cli update look`, `hub-cli update install` and `hub-cli update`.
