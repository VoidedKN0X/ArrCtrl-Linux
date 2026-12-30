# ArrCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/ArrCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/ArrCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/ArrCtrl-Linux?label=release)](https://github.com/VoidedKN0X/ArrCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native GTK4/libadwaita version of [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl), the app for
[Radarr](https://radarr.video/), [Sonarr](https://sonarr.tv/), [Lidarr](https://lidarr.audio/),
[Prowlarr](https://prowlarr.com/), [Bazarr](https://www.bazarr.media/),
[qBittorrent](https://www.qbittorrent.org/), [autobrr](https://autobrr.com/) and
[Cleanuparr](https://github.com/Cleanuparr/Cleanuparr), for Linux phones (postmarketOS/Alpine, Phosh).
Written in Rust against the services' own APIs, with the Ctrl Tonal look of ArrCtrl for Android. No Android runtime, no emulation, no web view.

## Screenshots

<p>
  <img src="data/screenshots/1-movies.png" width="200" alt="Movies from Radarr with download state">
  <img src="data/screenshots/2-movie.png" width="200" alt="A movie with its actions and settings">
  <img src="data/screenshots/3-calendar.png" width="200" alt="Upcoming episodes and releases">
</p>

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
and an optional ongoing "active downloads" notification. With notifications on, ArrCtrl keeps running when you close it and starts at login, so checks continue.
With [NtfyCtrl](https://github.com/VoidedKN0X/NtfyCtrl-Linux) installed and switched on, ArrCtrl doesn't keep running for this: NtfyCtrl's small service wakes it for each push or check. It then only keeps running while the "active downloads" notification is switched on.

**Servers**: every service is optional and you can add more than one of each; connection test,
self-signed certificates trusted per server by fingerprint, a red warning for plain HTTP over the
internet, and **import all your servers at once** by pasting one block of settings or scanning it as
a QR code (the format is in the [Android README](https://github.com/VoidedKN0X/ArrCtrl#import-all-servers-at-once)).

**Privacy and security**: API keys and passwords are encrypted with a key kept in the keyring
(gnome-keyring), and so is what the notification checks remember. **App lock** with its own PIN
(at least 6 digits, PBKDF2 with 600,000 rounds and a keyring pepper) and optional fingerprint unlock
through fprintd, wrong-PIN waits, lock again after a chosen time, and "Forgot PIN?",
which asks for the phone's own password and erases everything ArrCtrl keeps here, the lock last. While locked
(and with notifications off) your API keys and passwords stay encrypted with the PIN.

**Everything else**: an **encrypted backup** of ArrCtrl's own configuration in the same file format
as the Android app (API keys and passwords are never in it), `arrctrl://movie?tmdb=…` and
`arrctrl://series?tvdb=…&tmdb=…` links for other apps, **Play in JellyCtrl** and **Open in
SeerrCtrl** when those apps are installed, tablet layout, and English, Dutch, French and German.

**Short vibrations** when you switch tabs, flip a switch or type your PIN; a firmer one when you hold a
poster, a row or a torrent and after a wrong PIN. They follow the phone's own feedback setting
(feedbackd): on silent nothing vibrates. The app has no switch of its own for them.

**The Ctrl Tonal look**, as in ArrCtrl for Android: every screen built from deep tones of one
colour family (soft light ones in light mode), cards and settings lists as solid rounded blocks one
tone above the background with icons in small tiles, the download speed inside a glowing ring on
the Activity tab, square back buttons on every screen under a tab, and the floating pill tab bar
(see-through in the bar tone over a blur of what scrolls under it; the selected tab on a soft accent pill with its name). Dark and light
follow Phosh's dark-style setting or your choice (System, Light, Dark, Pure black). **Colour from
wallpaper** (on by default) takes the tones from the phone's accent colour, otherwise from ArrCtrl's
own indigo; **Reduce transparency** makes the tab bar solid. The system fonts only (the phone's monospace font for labels). And **a hidden easter egg**: hold a tab's
title for a moment.

## Install on your phone (postmarketOS / Alpine, aarch64)

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add arrctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

Download `ArrCtrl-Linux-<version>-aarch64-alpine.tar.gz` from the
[latest release](https://github.com/VoidedKN0X/ArrCtrl-Linux/releases/latest), then on the phone:

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-good
tar xzf ArrCtrl-Linux-*-aarch64-alpine.tar.gz && cd ArrCtrl-Linux-*-aarch64-alpine
sh install.sh
```

`gst-plugins-good` (and `libcamera` for phone cameras) is only needed to scan a QR code with the camera.

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum ArrCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify ArrCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/ArrCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

ArrCtrl only talks to the servers you add (and, if you turn on push, your own ntfy server). No
analytics, no crash reports, no third parties. API keys and passwords are kept encrypted, with a key in
the phone's keyring, and so is what the checks remember. **Run in the background** (Settings › Notifications)
decides whether ArrCtrl keeps running after you close it: off, nothing of ArrCtrl runs or starts at
login.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/ArrCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

## Not possible on Phosh

Hiding the app in screenshots and in the app switcher (no such feature
exists for apps there), the Android battery-optimisation and per-app notification channel settings
(Linux has neither), and ntfy push through the ntfy Android app: here ArrCtrl itself listens on a
topic of your ntfy server, which you enter on the Notifications screen. "Forgot PIN?" asks for the
phone's password first, as Phosh offers apps no way to ask for the phone's own screen lock.

## Development

Building from source and testing: [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

ArrCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/ArrCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| **ArrCtrl** (this app) | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0-only, like ArrCtrl. ArrCtrl is an independent app and isn't made by or affiliated
with the Radarr, Sonarr, Lidarr, Prowlarr, Bazarr, qBittorrent, autobrr or Cleanuparr projects.
