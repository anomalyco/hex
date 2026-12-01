# Releasing Hex

One run of the **Release** workflow (`.github/workflows/release.yml`)
builds, signs, and publishes every platform from one commit to the Anomaly
release service (`anomalyco/release`, `https://anoma.ly/release`). Hex's
names on the service are in [`plans/release-service.md`](plans/release-service.md).
The service's dev stage, `https://dev.anoma.ly/release`, is only for testing
the release service itself: Hex never publishes to it or reads from it. Builds
are tested before stable on the production service's `dev` channel.

Like OpenCode's release, building is split from everything that holds a
secret. `.github/workflows/` (Release, Deploy) and
`.github/release/` are the security boundary:

- **Build jobs** run repository code (cargo, build.rs, bun, makepkg, brew)
  with no environment, no secret, and no id-token, and make unsigned files.
- **Sign and publish jobs** run in the `release` environment, and the site
  deploy in `dev` or `production`. They check out only
  `.github/release/` (sparse checkout), and run only those scripts and
  SHA-pinned actions, on artifacts they treat as data. They never build,
  install dependencies, or run repository code or the artifacts. The one
  installed tool is the cf CLI that deploys the site, pinned with its
  integrity hashes in `.github/release/cf/package-lock.json` and installed
  with `npm ci --ignore-scripts` before the token is in the step's
  environment.
- **Artifacts** each carry a `SHA256SUMS`; the job that made one reports that
  manifest's digest as a job output, and every job that downloads it checks
  the digest and every file (`.github/release/verify-artifacts.sh`), so
  nothing swapped in between jobs is signed or published.

```ts
Release (push to dev: dev channel; workflow_dispatch on dev: channel check | dev | stable)
├─ plan                     .github/release/plan.sh: version, channel, tag, notes
├─ build                    build-desktop.yml: Linux x64 + ARM64 (Ubuntu 24.04) executables, .deb,  [build]
│                           .rpm (installed and run on Ubuntu and Fedora); Windows x64 + ARM64
├─ build-macos              Hex.app as anomaly.hex, ad-hoc signed (HEX_RELEASE_UNSIGNED)             [build]
├─ sign-macos               Developer ID inside-out, notarize + staple, ZIP + DMG (sign-macos.sh)     [release]
├─ verify-macos             validate-app.sh, Gatekeeper, updater requirement, launch                 [build]
├─ sign-windows             Azure Artifact Signing of both hex.exe, Authenticode check                [release]
├─ setup-engine             windows-setup-engine.yml (signed runs): the unsigned setup engine      [build]
│                           ISCC asks to sign
├─ sign-windows-engine      Azure Artifact Signing of that setup engine (Smart App Control)            [release]
├─ installers               windows-installers.yml: Setup.exe around them + the signed engine,        [build]
│                           tested on x64 + ARM64
├─ sign-windows-installers  Azure Artifact Signing of both Setup.exe                                  [release]
├─ check-linux, -macos,     stable, check: the full suites on the candidate (check-<os>.yml, called   [build]
│  -windows                 here; pull requests only compile, dev pushes run no checks)
├─ onboarding               stable, check: scripts/check-onboarding.sh (scene goldens + a first run   [build]
│                           in a clean data folder, Linux). Stable publishes only once these four pass
├─ publish                  OIDC: every signed target, then the release (release-service.sh); Nix     [release]
├─ github                   last: tag v<version> on the released commit (tag-release.sh), then the    [contents: write]
│                           GitHub release mirror (publish-github-release.sh); GITHUB_TOKEN only.
│                           check: pushes and deletes a throwaway v0.0.0-test-<run> tag
├─ aur-stage → aur          stable: makepkg + install from the published files → push-aur.sh          [build → release]
├─ homebrew-stage → homebrew stable: render + brew style/audit → push-homebrew.sh                     [build → release]
├─ record-aur, record-brew  OIDC: the package manager serves the version                              [release]
└─ dev-notes-stage → dev-notes  dev: PR titles since the last dev build (release-dev-notes.sh) →     [build → contents: write]
                            dev-notes.json on the dev-notes branch (publish-dev-notes.sh)
```

Without a platform's signing values, dev and check runs go on without that
platform (the summary says so); stable fails. To deploy the site after a
stable release, run **Deploy** (`deploy.yml`) from `production`.

### Signing values (`release` environment)

- macOS: secret `shared/APPLE_SIGNING_CERTIFICATE` (base64 `.p12`, no password,
  with the Developer ID Application identity for team `5NZ4Q7NXJ4`), secret
  `shared/APPLE_NOTARY_KEY` (the App Store Connect API `.p8`), and variables
  `APPLE_NOTARY_KEY_ID` and `APPLE_NOTARY_ISSUER_ID`. `macos-credentials.sh`
  imports them into a throwaway keychain and prints nothing secret.
- Windows: `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`,
  `AZURE_TRUSTED_SIGNING_ENDPOINT`, `AZURE_TRUSTED_SIGNING_ACCOUNT_NAME`,
  `AZURE_TRUSTED_SIGNING_CERTIFICATE_PROFILE`, with a federated credential for
  `repo:anomalyco/hex:environment:release` (docs/windows-signing.md).

### Release tags

`v*` tags are not restricted: tags trigger nothing. The final `github` job
pushes `v<version>` with the built-in `GITHUB_TOKEN` (`contents: write` on
that job only, no environment).

### Who can change the boundary

`.github/CODEOWNERS` names @thdxr for `/.github/`. GitHub has no push rulesets
(file-path restrictions) for public repositories, so the lock is the branch
ruleset "release boundary (.github needs Dax)" on `dev` and `production`:
pull requests only, with code-owner review, and Dax as the one bypass actor.
Repository admins can still change rulesets.

## The release service

The service authorizes the publish jobs by their GitHub OIDC token alone:
`registry/hex.json` in `anomalyco/release` admits repository `anomalyco/hex`
(by name and id) and workflow `.github/workflows/release.yml` running
from `dev` in the `release` environment. The production service has one Hex
publisher for artifact `desktop`:

```ts
release  refs/heads/dev  channels dev, stable, beta
```

Like OpenCode, every run uses one environment, `release`, with no required
reviewer; its deployment policy admits only the `dev` branch. The Release
planner sends pushes to the dev channel; stable requires an explicit dispatch.
The registry reserves beta for future use. No key or secret publishes:
only the `publish`, `record-aur`, and `record-brew` jobs present an OIDC
token, and the Windows signing jobs one for Azure.

The site deploy does not use `release`: it runs in the environment of the
site it deploys, so dev pushes never hold a token that can write the
production site.

| Environment | Branches | Reviewers | Used by | AWS role |
| --- | --- | --- | --- | --- |
| `release` | `dev` | none | Release sign and publish jobs, aur-check | `role/github/hex-release` |
| `dev` | `dev` | none | Deploy, from `dev` | `role/github/hex-dev` |
| `production` | `production` | none | Deploy, from `production` | `role/github/hex-production` |

`release` signs and ships builds; `dev` and `production` hold everything the
repo runs in that stage.

`publish` uploads each file under its own name with its SHA-256 (files over
95 MiB in 90 MiB parts), then posts the release naming each target by file
and hash, with distributions `direct`, `aur` (`hex-bin`), `deb-x64`,
`deb-arm64`, `rpm-x64`, `rpm-arm64`, `brew` (`anomalyco/tap/hex`), and `nix`.
It then downloads every published URL and compares it with the local bytes.
Package-manager entries gain a version only once that package manager serves
it: `nix` and the `deb`/`rpm` kinds at publish (the flake builds the release
commit; the packages are files of the release), `aur` after the push, and
`brew` after the cask push. Manifests are not signed;
clients check HTTPS, each file's size and SHA-256, and the OS code signature
(Developer ID on macOS, Authenticode on Windows). Linux has only the hash.

## Homebrew

`packaging/homebrew/hex.rb` is the cask `anomalyco/tap/hex`: the `anomaly.hex`
app from the release's `macos-arm64-dmg` file URL and SHA-256, `auto_updates
true` (Hex updates any writable `Hex.app` itself), a livecheck on the stable
manifest, and zap paths for the new identity and the shared `hex` data folder.
The `homebrew-stage` job renders it on a macOS runner and runs `brew style`
and `brew audit --cask --strict --online` in a local copy of the tap, without
secrets; the `homebrew` job pushes that verified file with the tap deploy key
(`.github/release/push-homebrew.sh`). Stable releases only.

## Channels

- `check` (the dispatch default, run from `dev`) builds, signs, and verifies
  every platform as `0.0.0-dev-<run number>` in `release` and publishes
  nothing anywhere: a dry run of the build and packaging.
- `dev` publishes a build of `dev` to the production service's `dev`
  channel (`https://anoma.ly/release/hex/desktop/dev.json`), which installs
  set to the Dev update channel follow and `https://anoma.ly/hex/download/dev`
  links. Every push to `dev` runs it, except pushes that change only `docs/`,
  `site/`, or Markdown; a running dev release always finishes, and only the newest push that lands meanwhile waits to run next (GitHub drops the ones between), and
  `gh workflow run release.yml --ref dev -f channel=dev`
  runs it by hand. It runs in `release`, which needs no approval. Each dev
  build's notes are the titles of the PRs merged since the previous dev
  build, without CI fixes and changes outside the app
  (`scripts/release-dev-notes.sh`); once the build is published they replace
  `dev-notes.json` on the one-commit `dev-notes` branch
  (`.github/release/publish-dev-notes.sh`, GITHUB_TOKEN only), which
  `https://anoma.ly/hex/files/dev-notes.json`, the changelog at
  `https://anoma.ly/hex/dev` (the dev release's `notes_url`), and the app's
  Restart to update read. A one-commit branch, not a bucket: the file changes
  without a credential and the site Worker serves it. The
  version is `0.0.0-dev-<run number>`, as OpenCode numbers its dev builds.
  Versions are display text that nothing compares: each channel has one
  current release and installs follow it, so a dev build below 2.3.1 is fine,
  and a rollback is making an earlier release current (the service's
  `promote` with a history `sequence`, or Make current in its admin panel).
  Every build is stamped with its channel (`HEX_BUILD_CHANNEL`); an install
  whose Update channel setting names another channel offers that channel's
  current release ("Switch to Stable 2.3.1") and switches only once the user
  confirms. Source, local (`HEX_LOCAL_BUILD=1`) and test builds never check or offer
  a switch. The first build after this change, 2.3.2-dev.<run> on
  2026-10-27, carried the new client to installs whose older client took only
  higher versions; every build since is `0.0.0-dev-<run>`. It publishes only signed builds, because the
  updater checks signatures: until `release` has the Apple secrets it has
  no macOS targets, and until Azure Artifact Signing works there it has no
  Windows targets (the run summary says so); Linux needs no signing. It
  publishes only the release: no GitHub release, AUR, Homebrew, Nix record,
  or site deploy. Publishing a dev build is not a release: it leaves
  `production` and the stable channel alone. Installs on
  the Dev channel check every 10 minutes and when the window opens or gains
  focus (at most once a minute), so a push reaches them within minutes of its
  run finishing.
- `stable`, dispatched from `dev` (`gh workflow run release.yml
  --ref dev -f channel=stable`), publishes the crate
  version from `Cargo.toml` to `https://anoma.ly/release`, the AUR, and
  Homebrew. It needs every platform signed and `docs/releases/<version>.md`,
  and refuses a version already tagged `v<version>` or `app-v<version>`.
  Tags trigger nothing. Only last, once every platform and the release
  service published, the `github` job tags `v<version>` on the released
  commit with `GITHUB_TOKEN` and the GitHub release `v<version>` (GitHub's
  "Latest"; SDK releases never take it) mirrors the files. A failed run leaves no tag. Releases through
  2.3.1 used `app-v<version>` tags, which stay as history. Deploy the
  production site afterwards with Deploy.

To ramp, halt, roll back, or force an update, use the service's actions
(`rollout`, `halt`, `promote` with a history `sequence`, `required`;
`anomalyco/release` docs/publishing.md) from the admin panel or a job with
the same OIDC identity.

## Cutting a release

Publish from `dev`. `production` is for site deploys only and moves by
fast-forward from `dev`.

A stable release is one Release Radar thread in `#abattoir`: the pre-flight
and the draft notes are posted there, Kit or Dax approves there, and the
announcement closes it. Steps 1 and 2 need no one's go-ahead and publish
nothing; nothing after them starts before the approval in step 3.

```ts
Release Radar (one #abattoir thread per stable release)
├─ 1 pre-flight   Release, channel: check, on the tip of dev        publishes nothing
├─ 2 draft        prep PR: version bump + docs/releases/<version>.md
├─ 3 approve      check run, onboarding scenes, and notes in the thread → go from Kit or Dax
├─ 4 release      merge the prep PR → Release, channel: stable → tag v<version>
├─ 5 site         fast-forward production → Deploy → download buttons and /hex/changelog
└─ 6 announce     the thread gets the changelog and GitHub release links
```

1. Pre-flight. Dispatch Release on `dev` with `channel: check`
   (`gh workflow run release.yml --ref dev -f channel=check`). It builds,
   signs, and verifies every platform, runs the full Linux, macOS, and
   Windows suites and the onboarding gate (`scripts/check-onboarding.sh`),
   and publishes nothing. Every push to `dev` has already published its
   dev-channel build (`https://anoma.ly/release/hex/desktop/dev.json`), so
   installs on the Dev update channel are running the candidate.
2. Draft. Open the prep pull request: bump `version` in `Cargo.toml` (and
   `Cargo.lock`) and add `docs/releases/<version>.md`. That file is the
   release's notes everywhere: the GitHub release's body and the release's
   entry on `https://anoma.ly/hex/changelog`
   (`site/src/changelog.ts`: a `## Hex <version>` title, `###` sections such
   as new, labs, and fixes, bullets, and `>` callouts for upgrade notes).
3. Approve. Post the check run, the onboarding result with its scene images,
   and the prep pull request in the release's `#abattoir` thread. A stable
   release needs an explicit go there from Kit or Dax.
4. Release. Merge the prep pull request, confirm it is the tip of `dev`, and
   dispatch Release on `dev` with `channel: stable`
   (`gh workflow run release.yml --ref dev -f channel=stable`); check the
   run's SHA. It runs the suites and the onboarding gate again on that commit,
   and after publishing tags it `v<version>`.
5. Site. Fast-forward `production` to the released commit. Deploy rebuilds
   the site there: the download buttons read the new stable release from the
   service, and `/hex/changelog` gains the release from its notes file, with
   nothing to edit by hand. `README.md` links the version-less
   `/hex/download/<target>` routes, so it needs no bump. `docs/releases/` is
   not a site deploy path: dispatch Deploy on `production` when the
   fast-forward brought no `site/` change.
6. Announce. Reply in the thread with
   `https://anoma.ly/hex/changelog#<version>` and the GitHub release once the
   site shows the release.
7. First release on the service only: set the informational item's version in
   `packaging/macos/legacy-appcast.xml` (a 2.4.0 / build 20400 placeholder) to
   the release, push it, deploy the old hosts' redirect, and publish the
   item for 2.3.1 Macs (both below, "Transition from Kit's hosting").

The Anomaly-signed macOS bundle uses `anomaly.hex` (SDK helper
`anomaly.hex.service`, virtual microphone driver `anomaly.hex.microphone.driver`,
test build `anomaly.hex.test`). Compared to 2.3.1 (`com.kitlangton.hex2`),
macOS treats `anomaly.hex` as a new app (fresh Microphone, Accessibility,
Screen & System Audio Recording, Launch at login, and `DisableUpdates`
managed-preference domain), while settings, history, and models live in `hex`
(2.3.1's `voice-control` is not imported).

Versions are display text and never compared: each channel has one current
release, which installs follow.

## Hosting

Hex lives under one path on anoma.ly (no subdomains) until a vanity domain
exists. `site/cloudflare.config.ts` defines both environments; `--mode`
picks one:

```ts
cloudflare.config.ts (cf deploy --prebuilt --mode <mode>, from CI only)
├─ production: Worker hex-production-site  routes anoma.ly/hex, anoma.ly/hex/*         bucket hex-production-files
└─ dev:        Worker hex-dev-site         routes dev.anoma.ly/hex, dev.anoma.ly/hex/* bucket hex-production-files

https://anoma.ly/hex/                      the site; downloads read the service's stable manifest at build time
├─ download/dev                            302 to the dev channel's macos-arm64-dmg, read per request
├─ dev                                     the dev builds' changelog, rendered per request from the dev-notes branch
├─ changelog                               the stable changelog, built with the site from docs/releases/<X.Y.Z>.md
├─ install-linux.sh, install-windows.ps1   the installers, copied from .github/release/ at build time
└─ files/                                  the one owner of every release file (below)
   ├─ install-linux.sh, install-windows.ps1, appcast.xml   built and served with the site
   ├─ dev-notes.json                                        the Release workflow's dev-notes branch
   └─ *-update.json, releases/…                             frozen 2.3.1 history, read-only from the bucket
```

Both Workers bind `hex-production-files` because the frozen 2.3.1 history is
the same for both and is only read; CI holds no R2 credential. The bucket's
old `install-linux.sh`, `install-windows.ps1`, `appcast.xml`, and
`dev-notes.json` objects are no longer read once this is deployed; delete
them after the cutover. The site's
download links come from `site/scripts/release-data.ts`, which reads the
stable manifest of the mode's service when the site builds; until the
service has a stable Hex release they name the frozen 2.3.1 downloads. The
installers fetch the stable manifest, download their target, check its size
and SHA-256, and write the direct-install receipt.

`/hex/download/dev` is the permanent team link to the newest Mac dev build:
the Worker reads its host's service `dev.json` on every request and redirects
to the `macos-arm64-dmg` file, or answers 404 with a plain message when no dev
release (or no Mac build of it) exists. The release service is another Worker
on the anoma.ly zone, so the site Worker sets the `global_fetch_strictly_public`
compatibility flag for that fetch to reach it. A DMG install updates itself
from the dev channel because it was built for that channel; installs from
the stable link switch in Settings › General › Update channel, after
confirming the switch.
The route ships with the Worker, so it goes live on each site when Deploy
deploys a commit that contains it.

Deploys run only from CI (`.github/workflows/deploy.yml`, Deploy): a push to
`dev` or `production` that touches a site deploy path deploys that site.
Deploy can also be dispatched from either branch; the mode always
follows the branch. Deploy is split like Release:

```ts
Deploy (mode = branch: dev | production)
├─ build    bun install + site/scripts/build.ts --mode <mode>, no environment or secret;   [build]
│           uploads site/.cloudflare/output (Build Output) with its SHA256SUMS digest
├─ deploy   sparse checkout of .github/release/; npm ci the pinned cf CLI; verify the           [<mode>]
│           artifact's digest; mint a 15-minute Cloudflare token; deploy-site.sh <mode>
└─ verify   the live site answers 200 and bun run check:downloads, no secret               [build]
```

The site's Worker code and assets come from repository code anyone with push
access can merge, so `.github/release/deploy-site.sh` treats the artifact as
untrusted: it deploys only the Build Output files, and only if the root config
is a non-preview build of that mode and the Worker config is exactly that
mode's Worker (`hex-dev-site` or `hex-production-site`), its two `anoma.ly`
routes, `workersDev`/`previewUrls` off, and the bindings `ASSETS`, `FILES`
(`hex-production-files`, read for the frozen history), and `CANONICAL_HOST`.
Any other Worker name, route, binding, key, Worker, or Container is refused: a
binding would give the Worker access to another resource, and the token can
write every Worker. A change to those parts of `site/cloudflare.config.ts`
therefore needs the matching change in `deploy-site.sh` (Dax).

Set once by hand on the anomaly account, because the config only binds them:
the files bucket (`cf deploy` provisions only unnamed bindings; a missing
named bucket fails the deploy) and an anoma.ly `http_config_settings` rule that
turns off Browser Integrity Check for `/hex/files/` on both hosts (it returned
403 to Python's default user agent). The site build serves the installers and
the appcast; the bucket only holds the frozen 2.3.1 feeds and artifacts, which
the Worker reads and never writes.

One short-lived token, minted per deploy:

- `deploy` runs in `<mode>`, assumes `role/github/hex-<mode>`
  (a 15-minute session, only a step output that the token step alone
  receives; cf never sees it), then runs `.github/release/cloudflare-token.sh`, which SigV4-POSTs to the
  token issuer in [anomalyco/secrets](https://github.com/anomalyco/secrets)
  and receives a 15-minute account-owned token with Individual Workers Editor
  on that mode's Worker only (`hex-dev-site` or `hex-production-site`) and
  Workers Routes Write (zone `anoma.ly`), pinned to the runner's request IP,
  at most ten live at once. The script masks it before writing
  `steps.cloudflare-token.outputs.token`, and only the Deploy step receives it
  as `CLOUDFLARE_API_TOKEN`. It has no R2 access: deploying a binding needs
  none, and `cf` skips provisioning a bucket it cannot read (a warning, not a
  failure). `deploy-site.sh`'s Worker-name check still applies. Routes are
  always written on deploy, and `cf` then needs Routes Write on the zone,
  which Cloudflare does not scope per route.
- Once `production` is promoted and its site deploys from the `production`
  environment, revoke the legacy `hex-site-deploy` token and drop any
  remaining site permissions from the `hex.release` issuer stage.

## Old clients (2.3.1 and earlier)

`https://anoma.ly/hex/files/` keeps serving the 2.3.1
`linux-update.json`, `windows-update.json`, `windows-aarch64-update.json`,
and their files from `hex-production-files`, frozen: nothing updates them
anymore, and those installs see no update on their own. The site Worker reads
the bucket binding; no CI job writes it. The new Hex is effectively a new
app (new updater, and on macOS a new bundle ID), so:

- **macOS:** the appcast at `/hex/files/appcast.xml` is
  `packaging/macos/legacy-appcast.xml`, served by the site build: one
  informational item that tells 2.3.1 users to download the new Hex from
  https://anoma.ly/hex (no enclosure, so Sparkle installs nothing). Edit that
  file and push; Deploy serves it. Superseded (2026-11-02): the 2.3.1
  (`com.kitlangton.hex2`) and Swift (`com.kitlangton.Hex`) feeds offer the
  released `Hex.app` ZIP signed with their shared EdDSA key
  (`CFBundleVersion` >= 30300, `sparkle:minimumSystemVersion` 15.0, `arm64`),
  so Sparkle's Install Update replaces the old app in place; once setup is
  ready, `anomaly.hex` asks any running retired Hex bundle to quit without
  importing Swift data. Keep `SUPublicEDKey` in `app/Info.plist`
  (`scripts/validate-app.sh` enforces it).
- **Windows signer:** the updater accepts only a Valid Authenticode signature
  whose signer is `AUTHENTICODE_SIGNER` in `src/updater/windows.rs` (OpenCode's
  Artifact Signing subject). Check the first Azure-signed Hex build's subject
  against it before a stable release; unsigned builds never update.
- **Linux and Windows:** the feeds stay at 2.3.1; the site and README tell
  users to reinstall. `HEX_RELEASE_SIGNING_KEY` (the ed25519 key 2.3.1's
  feeds were signed with) now signs every Linux executable Release publishes
  (`.github/release/sign-linux.sh`).

### Transition from Kit's hosting

Releases up to 2.3.1 compiled `https://downloads.hex.kitlangton.dev` (Kit's
personal `hex-releases` bucket; the website and installers used the `.com`
alias); later 2.3.x builds compiled `https://anoma.ly/hex/files`. Builds on
the release service compile `https://anoma.ly/release`.

- `hex-production-files` was seeded with byte copies of every object the old
  bucket served (the 2.3.1 feeds and artifacts, installers, the appcast, DMGs, Sparkle
  ZIPs, and Setup.exe installers).
- Both hosts are custom domains of `hex-releases` in Kit's personal
  Cloudflare account and serve the bucket directly until the redirect is
  deployed. The redirect is the Worker in `packaging/legacy-downloads/`
  (`hex-legacy-downloads`, routes `downloads.hex.kitlangton.dev/*` and
  `downloads.hex.kitlangton.com/*` → `https://anoma.ly/hex/files/<path>`,
  302, path and query preserved). Deploy it with Kit's personal Wrangler
  login, before the appcast at `/hex/files/appcast.xml` gains the notice, so
  old installs reach it on either host:

  ```sh
  bunx wrangler@latest deploy --config packaging/legacy-downloads/wrangler.jsonc
  ```

  It changes no bytes old installs get (`hex-production-files` holds copies
  of everything the bucket served), so it may go up before the notice.
  Sparkle and the Linux/Windows updaters (curl `--location`, HTTPS-only
  redirects, since the first updater) follow it, so those installs read the
  frozen 2.3.1 feeds and, once published, the informational appcast item. The
  The same Worker also redirects the legacy website hosts (`hex.kitlangton.dev`
  and `.com`, Custom Domains moved from `hex-voice-site`) with 301s to
  `https://anoma.ly/hex/` (`/download` → `macos-arm64-dmg`, installer scripts →
  `/hex/files/<name>`). The redirect must stay up while old installs remain;
  `wrangler delete` with the same config takes it down (reattach the website
  domains to `hex-voice-site` if rolling back).
- Kit's bucket stays as it is, frozen at 2.3.1, with its
  `pub-089d681d41754031a4aefa7017d8c2fb.r2.dev` endpoint: builds 2.0.9–2.1.16
  read that URL directly (no redirect is possible there), update to 2.3.1,
  and reach the new origin from there.
- Without the redirect, 2.3.1 Macs read the bucket's own `appcast.xml` and
  never see the informational item.

## Secrets

Release secrets live in AWS Secrets Manager (account `anomaly-secrets`), managed from
[anomalyco/secrets](https://github.com/anomalyco/secrets). Jobs in the `release` environment
(limited to the `dev` branch, with no required reviewer) assume `role/github/hex-release` with
GitHub OIDC and fetch only what they use. That role can read `hex/release/*` and the shared Apple, AUR and Homebrew
secrets. Set a value with `bun set hex release <NAME>` in that repo.

Credentials are step-scoped. `configure-aws-credentials` runs with
`output-env-credentials: false`, so the 15-minute AWS session is only a step output, passed
to the one step that needs it; that step reads its secrets with
`.github/release/with-secrets.sh`, which masks them, drops the AWS session, and runs the one
script that uses them. Nothing goes to `$GITHUB_ENV`, so no other step of the job (downloads,
notarytool, Azure signing, the release service) holds the AWS session or a secret. The Azure
signing action runs with `cache-dependencies: false`: the Actions cache is shared with build
jobs that run repository code.

| Secret | Use |
| --- | --- |
| (none) | publishing to the release service: the job's GitHub OIDC token |
| `hex/release/CLOUDFLARE_API_TOKEN` | legacy `hex-site-deploy` token; see Hosting for retirement |
| `shared/AUR_SSH_KEY` | pushes `hex-bin`; one key for every Anomaly AUR package (`github-actions-hex-aur`) |
| `shared/HOMEBREW_TAP_DEPLOY_KEY` | pushes `Casks/hex.rb`; one deploy key on `anomalyco/homebrew-tap` for every app (`anomaly-release`) |
| vars `AZURE_*` | Authenticode (docs/windows-signing.md); not secrets, `azure/login` uses OIDC |
| `shared/APPLE_SIGNING_CERTIFICATE`, `shared/APPLE_NOTARY_KEY`, vars `APPLE_NOTARY_*` | macOS signing and notarization (team `5NZ4Q7NXJ4`) |
| `hex/release/RELEASE_SIGNING_KEY` | ed25519 PEM; signs each Linux executable (`<target>-sig`), public key `.github/release/linux-signing.pub` and `src/updater/linux.rs` |
| `SPARKLE_ED_PRIVATE_KEY` | old 2.3.1 appcast key; unused, kept for old clients |

`dev` and `production` hold no secrets. Their roles,
`role/github/hex-dev` and `role/github/hex-production`, can read only their own
empty `hex/<mode>/*` folder; the site deploy only mints a 15-minute Cloudflare token for
its own Worker from the token issuer (`.github/release/cloudflare-token.sh`).

## Linux packages

- **Direct install** (`curl -fsSL https://anoma.ly/hex/files/install-linux.sh | sh`,
  copied from `.github/release/install-linux.sh` at the site build and served
  by the site Worker; stable, or dev until there is a stable release): the
  user-local version layout plus the `install.json` receipt; it updates
  itself from the service's manifest and the window offers "Update" (restart
  into the staged version). Deploy runs the installer test before it
  deploys and compares the served bytes with `.github/release/` afterwards.
- **AUR** `hex-bin` (`packaging/aur`, staged by `scripts/release-aur.sh`, pushed by `.github/release/push-aur.sh`):
  `/usr/bin/hex`, the desktop entry, and the systemd user unit
  `/usr/lib/systemd/user/hex.service`, from the release service's
  `linux-x64` (`x86_64`) or `linux-arm64` (`aarch64`) file. Not a prebuilt of the official `extra/hex` (a hex dump tool
  that installs `/usr/bin/hx`), so it neither provides nor conflicts with it;
  its description says so. Maintained under Dax's AUR account.
- **.deb and .rpm** `hex` (`packaging/linux/nfpm.yaml`, built by
  `scripts/package-linux.sh` with nfpm in the build jobs): the same three
  files as the AUR package, for x64 and arm64, published as
  `linux-<arch>-deb` and `linux-<arch>-rpm` (`hex.deb`, `hex.rpm`). There is no
  apt or dnf repository: the release service's `deb-<arch>`/`rpm-<arch>`
  distributions carry the command that downloads the stable package from its
  alias link and installs it with `apt` or `dnf`. Dependencies name Ubuntu
  24.04 packages (either name across its 64-bit time_t rename) and, for rpm,
  shared libraries, so Fedora and openSUSE both resolve them. Package versions
  turn the first hyphen into a tilde (`0.0.0~dev.42`, `2.5.0~beta.1`).
- **Nix**: `nix/package.nix` builds from source; flake inputs update it.
- **Source** (`scripts/install-linux.sh`): the version layout with a
  `source-build` marker; the checkout updates it.

An executable outside the user-local layout that the user does not own and
pacman, dpkg, or rpm owns (`/usr/bin/hex`), or that lives in the Nix store,
never self-updates; Settings says
"Updated by your package manager". Source installs say "Updated from your
source checkout".

Both Linux architectures build natively on Ubuntu 24.04 runners
(`ubuntu-24.04`, `ubuntu-24.04-arm`) inside a Debian 12 image
(`scripts/build-linux-release.sh`, `packaging/linux/build.Dockerfile`, with
Vulkan headers and glslc from Vulkan SDK 1.4.341), so every Linux file needs
only glibc 2.36 and GCC 12's libstdc++ (Debian 12, Ubuntu 23.04, Fedora 37,
current Arch). `.github/release/check-glibc-floor.sh` fails the build if the
executable needs a newer symbol, and the build installs the `.deb` and runs
the executables on Debian 12. ARM64 keeps the Vulkan backend like x64; ggml's CPU
kernels stay portable (`GGML_NATIVE=OFF`, baseline ARMv8-A). There is no
AppImage: the bare executable already runs without installing, and Hex's
systemd user unit and updater want a stable executable path that an AppImage
does not have.
