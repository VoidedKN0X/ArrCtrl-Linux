# ArrCtrl for Linux phones: development

Building, testing and the test hooks. What the app does and how to install it: [README.md](README.md).

## Build

```sh
scripts/make-sysroot.sh                            # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                   # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh    # build and install into the phone's ~/.local
scripts/make-release.sh                            # the release tarball
cargo run                                          # run on this computer for testing
```

## Test hooks

Test and debug hooks exist only in builds with the `testhooks` cargo feature, which is off by default
and never used by `scripts/build-phone.sh --release` or `scripts/make-release.sh`:
`scripts/build-phone.sh --profile phonetest --features testhooks`, `cargo test --features testhooks`.
Release binaries contain none of them.

For checking screens on a device: `ARRCTRL_TAB=calendar`, `ARRCTRL_PAGE=settings` (or `you`,
`notifications`, `health`, `movie/<server id>/<id>`, …), `ARRCTRL_THEME=light|dark|black` and
`ARRCTRL_IMPORT=servers.json` (adds the servers in that file, in the import format). `ARRCTRL_TEST=1`
runs a separate test instance with its own app ID and keyring items (point `XDG_CONFIG_HOME`,
`XDG_DATA_HOME` and `XDG_CACHE_HOME` at a temporary folder too), so testing never touches the
ArrCtrl you use. `scripts/make-icon.py` makes the app icon from the Android launcher icon. `ARRCTRL_TEST_FRAMES=<seconds>` scrolls the open tab's list for 4 s after that many seconds and prints the frame times; `CTRL_BLUR=0` turns the blur off and `CTRL_BLUR_RADIUS=<dp>` changes its radius (44 dp, as on Android).
