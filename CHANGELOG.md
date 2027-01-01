# Changelog

What changed in each release of ArrCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/ArrCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.ArrCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.40 (2027-01-01)

**Fixed**

- With the phone on its side and the keyboard open there is only a low strip left for the app. The field you type in now stays in sight there in more cases, also with very large text
- When an ntfy server sends the app on to another server, that one is no longer told the address the app came from
- A newer library for the connection with the phone's keyring, where the app keeps its keys

Tested on a PC with the phone's system and made-up servers: a torrent and a series added, a backup made and deleted, the queue, a new custom format; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.39 with a PIN, a wrong and the right PIN, five starts while locked. Not tried: real servers.

## v1.0.39 (2027-01-01)

**Fixed:** **No more made-up numbers from qBittorrent.** qBittorrent says -1 for what it doesn't know, and ArrCtrl showed that as 0. What isn't known is now left out:

- The free space on the Activity page, for example just after qBittorrent started.
- The size and the pieces of a magnet link that has no data yet.
- Seeds, leeches and peers of a tracker that hasn't answered.

Tested with real qBittorrent 4.6.7, 5.1.4, 5.2.4 and 5.3.2 on a PC, and the pages with a stand-in.

## v1.0.38 (2027-01-01)

**Fixed:** **Changing a torrent's share limits in qBittorrent reset two settings the app doesn't show:** what happens when a limit is reached (qBittorrent 5.2 and newer) and whether one or all limits must be reached (5.3). Both now stay as they are. If you changed share limits with an earlier ArrCtrl and want "Remove" or another action for that torrent, set it again in qBittorrent.

- When a server refuses a change, the app now shows the server's reason instead of only "HTTP 400".
- Turning a Prowlarr indexer or an autobrr filter on or off: when the server refuses it, the switch goes back.
- Adding a torrent that qBittorrent already has no longer says "Queueing is turned off" or "didn't accept this as a torrent".
- Long messages are no longer cut off at the top and bottom in a narrow window.

Tested with qBittorrent's own program (4.6.7, 5.1.4, 5.2.4 and 5.3.2): every action and mode set, then the limits changed three times each, and read back. An indexer that Prowlarr 3.2.1 itself refused to turn on. The Prowlarr page on a PC in the phone's system against a stand-in.

## v1.0.37 (2027-01-01)

**Large text and longer languages.** When you add a server, the choice between an API key and a username with password goes below each other if the words don't fit beside each other; before, a word could be cut or break in the middle. The long German and Dutch words on that page and in the settings also break at a proper place.

**Easier to compare a certificate.** The fingerprint of a server's own certificate is shown in groups of four pairs, and a line no longer ends in the middle of one.

**Settings saved for the first time are always kept.** Rarely, a file that was read at the very moment it was first saved counted as unreadable until the next start. That was found in a test, never seen in the app.

Seen on a PC with the phone's system: 19 pages in German and French on a screen of 360 points, also with larger text; starting with the app lock's file cut short, missing and damaged: ArrCtrl stayed locked; 400 starts, half of them on one processor core and half of them with the app lock on. On a Fairphone 6: the update from the version before with a PIN, a wrong and the right PIN, and five locked starts. Not seen on the phone itself: the page where you add a server.

## v1.0.36 (2026-12-31)

**Fixed:** **Speed limits and numbers.** A speed limit typed as 1.5 was saved as 15, and one that is no number at all as no limit, both for one torrent and for the whole of qBittorrent. In quality profiles and custom formats a number that you emptied or mistyped could be saved as one of the keys you typed on the way. This was so in every version from 1.0.0 to 1.0.35. Now such a text is marked in red, and nothing is saved until it's right; an empty speed limit or 0 still means no limit, and a limit you don't touch stays exactly as it was. If you changed limits, scores or sizes in ArrCtrl, look at them once on your server's own web page.

When you turn push off or change its address, the connection to your ntfy server closes at once; it stayed open until the app ended.

Tested on a PC with the phone's system and made-up servers: limits, scores and sizes typed key by key, emptied and mistyped, with what the server got read back; 400 starts with and without a PIN. The ntfy connection only in an automatic test. On a Fairphone 6: the update from 1.0.35 with a PIN, a wrong and the right PIN. Not tried: a real server.

## v1.0.35 (2026-12-31)

**Fixed:** **The page shows what was read from a file.** After "Restore from a backup" it went on showing the choices from before until you left it; now it shows the new ones at once. After a window to save a file, the app could now and then close by itself; that is fixed. Tested on a PC with the phone's system and made-up data: a backup saved, every choice changed and the backup read back, with the page compared before and after and after a restart; 400 starts with and without a PIN. On a Fairphone 6: the update from 1.0.32 with a PIN, a wrong and the right PIN. Not tried: a real server.

## v1.0.34 (2026-12-31)

**Corrected: the privacy text in the settings.** It said that ArrCtrl only talks to your own servers. It now also says that, with push through ntfy on, it connects to the ntfy server you chose. What the app connects to hasn't changed.

Checked on a PC with the phone's system and made-up data: the settings page in English, Dutch, German and French on a screen of 360 points, also at 1.3 and 2 times the text size. On a Fairphone 6: updated from the last version with an app PIN, a wrong and the right PIN, five starts, the settings page. Not tried: a real finger on the screen.

## v1.0.33 (2026-12-31)

"Forgot PIN?" now erases only once your phone's keyring is open. The keyring can ask for its password first, and that question can stay up for two minutes; before, your servers and settings were already deleted while it waited (found by reading). Close the question, leave it unanswered or answer the phone's own question with no, and nothing is touched: the page says the lock is still on. Checked on a Fairphone 6 with made-up data and a test build of the same code: updated from 1.0.32 with a PIN, a wrong PIN refused, the right one opens, five locked starts in a row, and "Forgot PIN?" to its end. On a PC with the phone's system: every file compared before and after for each of those answers, and the pages in German and French on a window 360 px wide.

## v1.0.32 (2026-12-30)

**Fixed: two quick taps on "Try again".** When a server that didn't answer came back, the second tap opened the film that had just appeared under your finger. The list now waits a moment before it takes its place.

**Large text:** a torrent's facts stand under their names instead of in a narrow column, the hints in empty fields and long page titles get smaller instead of being cut off or broken, the descriptions in the settings show their whole text, and names in lists take up to three lines.

**Also:** "Downloaded" and its translations fit on the posters, small covers keep their size beside long names, and the refresh button of Series stands on the right as on the other pages.

Tested on a Fairphone 6: updating over 1.0.31 with an app PIN, a wrong and a right PIN, five starts from the lock page, and large text. The rest was seen in the same system on a PC, with made-up servers; the start was repeated 200 times there. Turning the phone itself and a finger on the screen were not tried.

## v1.0.31 (2026-12-30)

**Fixed: magnet links from other apps.** A magnet link that you opened with ArrCtrl was put on the "Add torrent" page in a form that couldn't be added: the button stayed grey. It can be added now.

**Fixed: a keyring that answers late.** If your phone's keyring still waits for its password when you type your PIN, the lock page now says "Waiting for the keyring" and ArrCtrl opens by itself as soon as the password is given. Before, it gave up after 15 seconds and you had to type the PIN again.

**"Try again" on a server that couldn't be reached.** The card has a button now that asks this server once more, and the keyring too if you said no to its question. If the sign-in is gone from this phone, the button is "Sign in again" and opens the server's page with its address filled in.

**Very large text:** the name of the open tab is whole. The titles of films, series, artists and albums get a second line, and the queue, the torrents, the calendar and the history go on in the next line.

**The lock page on its side** goes back to its top after a wrong PIN, so "Wrong PIN" is in sight.

Tested on a Fairphone 6: updating over 1.0.30 with an app PIN, a wrong and a right PIN, five starts from the lock page, and large text. The rest was seen in the same system on a PC, with made-up servers; the start was repeated 200 times there. Turning the phone itself and a finger on the screen were not tried.

## v1.0.30 (2026-12-30)

A damaged picture, a poster or a picture you pick for "Scan QR", could make the app stop responding; now a poster's place stays empty, for a QR picture you get "Can't read that picture", and the app keeps working (seen on a PC with the phone's system, not on a phone). With large text, a long quality name no longer makes the Activity page wider than the screen, and page titles take a second line instead of ending in "…". On its side, the page for your PIN stays at the top, so you see "Wrong PIN" also when you type on a keyboard. When the phone doesn't confirm that it's you after "Forgot PIN?", the app now says that nothing was deleted.

## v1.0.29 (2026-12-29)

The page with updates and a long log message scroll when your finger starts on the text; before, that marked the text. A tap or click there no longer makes the page jump, and the list of changes no longer darkens when you tap it. With a mouse you can still mark text. Leaving a page while its answer is still on the way no longer risks closing the app. Scrolling by finger was tested on a PC with a simulated touch screen, not yet with a real finger on the phone.

## v1.0.28 (2026-12-29)

Holding a poster or row that was only half in sight opened the movie or series instead of selecting it, and so did holding between two rows of the list; both select now. With something selected, the Series page was wider than the screen at double text size; it fits now. A long text, such as links in "Add torrent", scrolls along while you type. In a low window (the phone on its side, with the keyboard open) the title, search and filters scroll along with the list, and the search field stands at the top. Tested on a PC with the phone's system and stand-ins for the servers, at normal and double text size; holding, a long text, and the update from 1.0.27 with PIN unlock, a new PIN and a restart were also checked on a Fairphone 6. Real servers were not tried.

## v1.0.27 (2026-12-28)

With the phone on its side, the whole Activity page now scrolls, so the queue and the torrents are no longer squeezed below the speed ring, and Movies and Series use the screen to its lower edge. In large text, the buttons and choices in questions are whole words, below each other when there is no room. The key your saved sign-ins are encrypted with is now read back from the keyring before it is used. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in ArrCtrl. Found by testing on a PC, with the phone on its side there only; the speed limits, location and share limits of a torrent, the pages in large text and the update with a change of the PIN were also checked on a Fairphone 6.

## v1.0.26 (2026-12-27)

The lists in Activity stay where you scrolled to when they refresh; after a tap on a filter they could jump back to the top.

## v1.0.25 (2026-12-27)

What you ask for while a sheet is open now says so on that sheet when your server refuses it: adding a movie, series or artist, changing speed limits. The message used to stay hidden behind the sheet. A file's priority that qBittorrent refuses is said with the real reason. A picture of a QR code that can't be read, or has no code in it, says so. The sheets for adding are as high as what is in them. (Seen on a Fairphone 6 with made-up servers. With the on-screen keyboard open it isn't tested on the phone, only in a shortened window on a PC.)

## v1.0.24 (2026-12-27)

Leaving Settings while ArrCtrl asked for your finger could still turn fingerprint unlock on. The question now ends when you leave the page. (Seen on a Fairphone 6 with a stand-in fingerprint reader; not tried with a real finger.)

## v1.0.23 (2026-12-27)

**Fixed:** When the app lock comes on while your PIN is being checked or while "Turn off app lock" is still at work, the lock now stays on and the PIN is asked again; before, the lock could go off anyway (found by reading the code). Unlocking with your fingerprint: the app asks for your finger on every lock while it is in front, stops asking when you leave it, and tries once more when another program has the reader. Before, the reader could stay busy after you left, so that nothing else could use it. A setting you change now counts everywhere in the app at once. A picture that was only half saved, for example because the phone's storage was full, is no longer shown like that for days. A key or password that a server refused is no longer sent again by itself, also not by the checks in the background; "Retry", a refresh or opening the app sends it once more. You get one notification about it when notifications are on. On a torrent's page, a button that you press while the page refreshes still works. When the app locks while you are changing your PIN and a finger opens it again, the current PIN is asked first once more; before, a new PIN could be set without it. The delete key of the PIN page has a name for screen readers. Short messages at the bottom are no longer broken inside a word, and long ones stay inside their frame. Dates are in your phone's language. With very large text, pages are no longer wider than the screen: long words, buttons and rows go on a second line. Checked with a stand-in server on a Fairphone 6 and on a PC with the phone's system; the fingerprint only with a stand-in reader, not with a real finger.

## v1.0.22 (2026-12-26)

**Fixed:** Another app could bring up the page that sets a new PIN while the app lock was on; it can't any more (found by reading the code). Of the pages asked for while ArrCtrl is locked, only the last one opens after unlocking. A magnet link or a torrent file that you open with ArrCtrl while it is locked waits until you have unlocked it. When a change went out and no answer came, ArrCtrl no longer says that it can't reach the server, but that it isn't known whether it was done, so check on the server first. A web page that comes back instead of the server's answer, such as a proxy's sign-in page, no longer counts as done. An answer that breaks off halfway shows an error instead of an empty list. When something can't be saved, for example because the phone's storage is full, ArrCtrl says so. Turning on "Unlock with fingerprint" asks for your PIN first. The PIN pages in Settings have a back button, and leaving one while the PIN is being checked no longer turns anything on or off afterwards. Checked with stand-in servers and a stand-in fingerprint reader on the phone; real servers, a real finger and a torrent file opened while locked haven't been tried.

## v1.0.21 (2026-12-26)

**Fixed:** With the app lock on, or while the phone's keyring doesn't answer, ArrCtrl no longer asks your servers without the login, which qBittorrent could count as failed sign-ins; it says why instead, and goes on by itself when the keyring answers. A login that can't be read any more is named as such. A damaged settings or server file is kept aside and reported, and the app lock stays on when its file is damaged. Nothing is saved unencrypted without the keyring. A change that the server sends on to another address is no longer taken for done. Saving a backup no longer cuts an older file short when the phone is full. The PIN keys stay in place when the text above them changes. **New:** short vibrations in the same places as on Android; they follow the phone's feedback setting. Checked on a Fairphone 6 with a test server. Not tried: real servers, the live updates of Radarr, Sonarr and Lidarr, push notifications, scanning a QR code and the fingerprint; the vibrations were seen as requests to the phone, not felt.

## v1.0.20 (2026-12-24)

**Fixed:** If your phone's keyring doesn't answer, ArrCtrl says so and no longer calls your PIN wrong, also when you turn off the app lock. After wrong PINs, a wait that is over no longer starts again when you open ArrCtrl again. Buttons such as Add torrent no longer show a broken picture, and Source code and Report a bug now open this app's own page.

## v1.0.19 (2026-12-24)

Panels that slide up from the bottom, such as the global speed limits and a download's details, now open at their full height. Before, some showed only the first line.

## v1.0.18 (2026-12-23)

While ArrCtrl is locked, its PIN page no longer wakes the phone twice a second.

## v1.0.17 (2026-12-23)

"Forgot PIN?" now erases everything ArrCtrl keeps on this phone (servers, saved pictures, settings) and says exactly what goes, as on Android; cut off halfway, it finishes at the next start.

## v1.0.16 (2026-12-23)

Long tick-box texts, such as when deleting a torrent, now wrap at large text instead of being cut off.

## v1.0.15 (2026-12-23)

"Forgot PIN?" now asks twice, deletes the servers with their keys first and takes the lock off last. If the app is stopped halfway, the reset is finished at the next start, before anything is shown. A tap on a torrent is no longer lost when the list refreshes, and the names under the buttons of a series are whole in German.

## v1.0.14 (2026-12-23)

Fixed: tapping a found release did nothing. At large text, the download speed ran over its ring and names on Activity and on a film's page were cut off.

## v1.0.13 (2026-12-22)

**Fixed:** the statistics page and "Saved on the server" are now fully in Dutch, French and German.

## v1.0.12 (2026-12-22)

If the keyring does not answer at start, the app no longer makes a new key in place of the one your saved data is sealed with; it waits and tries again next time.

## v1.0.11 (2026-12-22)

Tapping the tab you are already on scrolls its list back to the top. Messages show above the tab bar and wrap instead of being cut off. Activity shows the full names of Queue, Torrents and History in French and German. On the Music page the Wanted button has its own icon. The QR code reader was updated (a security fix in one of its parts).

## v1.0.10 (2026-12-16)

The app lock is harder to get around: the lock stays on when its settings file is removed, the wait after wrong PINs survives a restart, the app locks when the phone's screen locks, and Forgot PIN asks for the phone's password first.

## v1.0.9 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.8 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.7 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.6 (2026-12-14)

Can hand its notifications to NtfyCtrl, the shared ntfy service: one small background process for all Ctrl apps instead of each app staying resident. Notifications look exactly the same. Without NtfyCtrl the app works on its own as before.

## v1.0.5 (2026-12-14)

Screens line up with the Android app: content and top bars 20 px from both edges, no doubled top bar padding.

## v1.0.4 (2026-12-14)

The Ctrl Tonal look of the Android app: colours from one tone (colour from the system accent by default), floating tab bar, new hero, cards, switches and top bars, new app icon, system fonts. Download speed in a Pulse ring; the Arr, matey! easter egg as on Android.

## v1.0.3 (2026-12-14)

Dutch Activity tab no longer runs off the screen; Add torrent category row layout; app icon now shows right after install.

## v1.0.2 (2026-12-13)

The app could make two encryption keys at once and lose data sealed with the first; background checks could hang the first time they needed the keyring.

## v1.0.1 (2026-12-13)

Background checks could hang the first time they needed the keyring.

## v1.0.0 (2026-12-13)

First release.
