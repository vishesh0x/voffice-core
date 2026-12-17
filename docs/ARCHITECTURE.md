# Architecture: how the Voffice repositories fit together

Voffice was one monorepo (`voffice`). It is now split by platform, with everything shared in this repository:

| Repository | Holds | Depends on |
|---|---|---|
| **voffice-core** (this repo) | `shared/` Kotlin/JVM models, codecs, format detection, Rust bindings; `rust/` native core + UniFFI FFI | nothing |
| voffice-android | `app/` Android UI, rendering, scanner, OCR; store metadata (`fastlane/`, `docs/`) | voffice-core as Gradle module `:shared` |
| voffice-mac / voffice-linux (planned) | platform UI | voffice-core (`shared/` + `rust/`, plus `jna`/`kxml2`) |
| voffice-web | website | nothing |

The public API surface an app codes against is documented in [API.md](API.md).

## The connection contract

An app repository consumes core in exactly three places, all relative to the `shared/` module itself, so the same
build files work standalone, from a sibling checkout, and from a git submodule:

1. **Gradle module** — the app's `settings.gradle.kts` includes core's `shared/` as `:shared`
   (`implementation(project(":shared"))` in the app). Lookup order in voffice-android:
   `-PvofficeCoreDir`, `$VOFFICE_CORE_DIR`, sibling `../voffice-core`, then the `voffice-core/` submodule.
   Sibling-first is deliberate for development (core edits are live); the submodule pins the exact commit for
   releases and CI. `VERSION` in this repo and `voffice.coreVersion` in the app's `gradle.properties` declare the
   pairing; the app warns on a mismatch but never fails, because a sibling ahead of the app is normal mid-change.
2. **Native libraries** — `:shared:buildRustCore` runs `rust/build-android.sh`, generates the UniFFI Kotlin bindings
   into `shared/src/rust/kotlin` (git-ignored, regenerated), and writes the Android `.so` files to
   `voffice.jniLibsDir` from the app's `gradle.properties` (voffice-android: `app/src/rust/jniLibs`, git-ignored).
   Standalone, they land in `shared/build/jniLibs`. `rust/` is always resolved as the sibling of `shared/`.
3. **Test corpus** — the real files every format test opens live once, in `shared/src/test/resources/corpus`.
   Shared tests find them through the `corpus.dir` system property; app tests add that folder to their test
   resources and load them from the classpath. Add new corpus files here, never in an app repository.

## Versioning and releases

- Bump `VERSION` here when the shared API or behaviour changes in a way apps must notice; bump the app's
  `voffice.coreVersion` and its submodule pointer in the same change that adopts it.
- To update the submodule in voffice-android: `git -C voffice-core pull` (or checkout a tag), then commit the
  `voffice-core` gitlink change in voffice-android. Dependabot also opens submodule update PRs.
- CI in each repository proves the connection on every push: core runs the Rust and shared JVM tests standalone;
  voffice-android checks out with submodules and assembles + unit-tests the app against the pinned core.

## Rules that keep the split clean

- No Android (or any platform) classes in `shared/`; platform hooks are interfaces the app implements
  (e.g. `Pictures.codec`, `PdfBackend`, `ScanBackend`).
- No app-repository paths in core build files; anything an app must supply arrives as a Gradle property
  (`voffice.jniLibsDir`, `voffice.ndkVersion`, `voffice.corpusDir`).
- Generated code (UniFFI bindings, `jniLibs`, `rust/target`) is never committed.
