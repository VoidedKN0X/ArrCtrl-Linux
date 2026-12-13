# ArrCtrl for Linux phones

A native GTK4/libadwaita version of [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl), the app for
[Radarr](https://radarr.video/), [Sonarr](https://sonarr.tv/), [Lidarr](https://lidarr.audio/),
[Prowlarr](https://prowlarr.com/), [Bazarr](https://www.bazarr.media/),
[qBittorrent](https://www.qbittorrent.org/), [autobrr](https://autobrr.com/) and
[Cleanuparr](https://github.com/Cleanuparr/Cleanuparr), for Linux phones (postmarketOS/Alpine, Phosh).
Written in Rust against the services' own APIs, with the Ctrl series look of the Android app. No
Android runtime, no emulation, no web view.

## Install on your phone (postmarketOS / Alpine, aarch64)

Download `ArrCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/ArrCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-good
tar xzf ArrCtrl-Linux-*-aarch64-alpine.tar.gz && cd ArrCtrl-Linux-*-aarch64-alpine
sh install.sh
```

`gst-plugins-good` (and `libcamera` for phone cameras) is only needed to scan a QR code with the camera.

## Features

Everything ArrCtrl for Android does, on a Linux phone:

**Movies and Series**: your Radarr and Sonarr libraries as a poster grid or list, with search,
filters, six or seven sort orders, several servers, downloading badges and bulk edits (monitor,
quality profile, search, delete). Each movie and series page has automatic and interactive search,
monitoring, quality profile, minimum availability or series type and season folders, root folder
(with moving the files), tags, refresh, renaming with a preview, file details, history and delete.
Seasons and episodes with monitoring, season and episode search, interactive season search and
episode files. Add movies and series by title or id.

**Music**: your Lidarr artists and albums, with add, search, monitoring, profiles and history
(shown when you have a Lidarr server).

**Wanted**: Radarr, Sonarr and Lidarr's missing and cutoff-unmet lists, with search for one item, a
selection or everything.

**Calendar**: upcoming episodes (at their air time, in your phone's time zone), movies (cinema,
digital and physical release dates) and album releases, as an agenda or a month grid, filtered by
type, by server and by monitored status; tap an entry to open it.

**Activity**: the Radarr, Sonarr and Lidarr queues (with manual import for Radarr and Sonarr),
updated live as the servers report changes (SignalR), your qBittorrent torrents with full controls
(stop/start, force start, recheck, category, tags, queue position, speed limits, set location with
recent folders, share limits, files with priorities, trackers, peers, delete), the global normal and
alternative speed limits, and the history.

**Add torrents** from magnet links and `.torrent` files: ArrCtrl opens `magnet:` links and
`.torrent` files from other apps.

**Subtitles** through Bazarr on every movie and episode: see what's there, get any other language,
or pick one yourself. **Prowlarr** indexers, stats and cross-indexer search, **Bazarr** wanted,
providers and history, **autobrr** filters, releases and IRC, **Cleanuparr** stats, jobs, strikes and
events.

**System health** for every server in one place, with low disk space warnings. **Quality profiles
and custom formats**: edit a profile's allowed qualities, upgrade limit and custom format scores, and
edit, add and delete custom formats and their conditions. **Statistics** of your libraries and
downloads. **Backups, updates and logs** of your Radarr, Sonarr, Lidarr and Prowlarr servers.

**Notifications**: background checks every 15 minutes to 3 hours, plus instant wake-ups through
your own [ntfy](https://ntfy.sh/) server: grabbed, downloaded, failed and stuck downloads, finished
torrents, health warnings, low disk space and servers that stop answering, per kind and per server,
and an optional ongoing "active downloads" notification. With notifications on, ArrCtrl keeps
running when you close it and starts at login, so checks continue.

**Servers**: every service is optional and you can add more than one of each; connection test,
self-signed certificates trusted per server by fingerprint, a red warning for plain HTTP over the
internet, and **import all your servers at once** by pasting one block of settings or scanning it as
a QR code (the format is in the [Android README](https://github.com/VoidedKN0X/ArrCtrl#import-all-servers-at-once)).

**Privacy and security**: API keys and passwords are encrypted with a key kept in the keyring
(gnome-keyring), and so is what the notification checks remember. **App lock** with its own PIN
(at least 6 digits, PBKDF2 with 600,000 rounds and a keyring pepper) and optional fingerprint unlock
through fprintd, wrong-PIN waits, lock again after a chosen time, and "Forgot PIN?". While locked
(and with notifications off) your API keys and passwords stay encrypted with the PIN.

**Everything else**: an **encrypted backup** of ArrCtrl's own configuration in the same file format
as the Android app (API keys and passwords are never in it), `arrctrl://movie?tmdb=…` and
`arrctrl://series?tvdb=…&tmdb=…` links for other apps, **Play in JellyCtrl** and **Open in
SeerrCtrl** when those apps are installed, light, dark and pure black themes, the system accent
colour or ArrCtrl's own, reduced transparency, tablet layout, and English, Dutch, French and German.

Not possible on Phosh: hiding the app in screenshots and in the app switcher (no such feature
exists for apps there), the Android battery-optimisation and per-app notification channel settings
(Linux has neither), and ntfy push through the ntfy Android app: here ArrCtrl itself listens on a
topic of your ntfy server, which you enter on the Notifications screen. "Forgot PIN?" asks for your
fingerprint first when one is enrolled, as Phosh offers apps no way to ask for the phone's own
screen lock.

## Build

```sh
scripts/make-sysroot.sh                            # once: the phone's libraries (Alpine aarch64)
scripts/build-phone.sh --release                   # cross-build for the phone
PHONE=user@172.16.42.1 scripts/install-phone.sh    # build and install into the phone's ~/.local
scripts/make-release.sh                            # the release tarball
cargo run                                          # run on this computer for testing
```

For checking screens on a device: `ARRCTRL_TAB=calendar`, `ARRCTRL_PAGE=settings` (or `you`,
`notifications`, `health`, `movie/<server id>/<id>`, …) and `ARRCTRL_IMPORT=servers.json` (adds the
servers in that file, in the import format).

License: GPL-3.0-only, like ArrCtrl. ArrCtrl is an independent app and isn't made by or affiliated
with the Radarr, Sonarr, Lidarr, Prowlarr, Bazarr, qBittorrent, autobrr or Cleanuparr projects.
