<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/iconos/noche.svg">
  <img src="assets/iconos/rojo.svg" width="160" alt="Todo Downloader: a diamond arrow with a lightning bolt around it">
</picture>

# Todo Downloader

**A lightweight, bloat-free desktop download manager.**
Written in Rust. A single portable executable — no runtime, no Java, nothing to install.
A Windows installer is published alongside it for anyone who prefers one.

[![Build](https://github.com/AcidClawX41/todo-downloader/actions/workflows/build.yml/badge.svg)](https://github.com/AcidClawX41/todo-downloader/actions/workflows/build.yml)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
![Rust](https://img.shields.io/badge/Rust-2021-orange?logo=rust)
![egui](https://img.shields.io/badge/GUI-egui%200.28-blue)
![Platforms](https://img.shields.io/badge/Windows%20%7C%20Linux%20%7C%20macOS-lightgrey)

</div>

---

## See it in action

**A queue that survives anything.** *This one first*, a speed limit for all of it,
and then the app is killed in the middle: on opening it again, everything carries
on where it was (by itself if you switch that on in *Settings → Downloads*, as
here; otherwise it waits paused).

![Reorder the queue, kill the app mid-download and see it resume](docs/media/demo-queue.gif)

**Quality, or only the sound.** Paste a video, choose the maximum resolution or
MP3, M4A or Opus, and the folder.

![Paste a video link and choose its quality or only the sound](docs/media/demo-quality.gif)

**A shared folder, whole.** MediaFire, Google Drive, Dropbox, GoFile and four more:
paste the link and each file is one row, with its real name and in its subfolder.

![Paste a shared folder link; it unfolds into one row per file and downloads](docs/media/demo-hosts.gif)

**Search and download from the eMule network**, with nothing else installed: each
result with its seeders and leechers, and each download with who sends it and
from which country. It asks the servers and Kad, the network that needs none.

![Search the eMule network, with seeders and leechers, and tick the files to download](docs/media/demo-emule-search.gif)

![Two eMule downloads with the country, program and speed of who sends them](docs/media/demo-emule-download.gif)

**What fills your drive.** Folders, a map where each file is as big as the space it
takes, and the biggest files, hidden ones too. What you tick goes to the Recycle Bin.

![Look at a folder by list and by map, find the big hidden files, and move them to the Recycle Bin](docs/media/demo-disk.gif)

**The Night theme**, with its own icon.

![Switch to the Night theme and back; the icon changes with it](docs/media/demo-night.gif)

<sub>Recorded with the real application. The shared folder is a real GoFile one,
with pictures made for this; the rest runs on a local test network, where files,
servers and speeds are test ones, addresses are blurred, and the eMule download
runs at double speed.</sub>

**A Threads profile, analysed without signing in.** Every photo at its original
resolution, carousels marked `1/4…4/4`, pick what you want and it lands in a
folder named after the account.

![Analyse a Threads profile, pick, download](docs/media/demo-threads.gif)

**A Hugging Face model repository.** The files are listed with their size;
quantisations are alternatives, so none comes ticked. Pick one and watch the
counter add up its size, then download it over several connections.

![Pick a GGUF quantisation from a Hugging Face repository and download it](docs/media/demo-huggingface.gif)

**Kemono, through its public API.** Search a creator, open them with the site's
own thumbnails, choose, download. No account and no cookies.

| Search a creator | Preview and pick | Downloaded |
|:---:|:---:|:---:|
| ![Kemono creator search](docs/media/kemono-search.png) | ![Kemono preview grid](docs/media/kemono-preview.png) | ![Kemono downloads completed](docs/media/kemono-downloads.png) |

**Torrents and eMule, with who sends you what.** Each person with their country,
looked up inside the app without asking anyone.

| Torrent | eMule |
|:---:|:---:|
| ![A torrent with its seeders and leechers, by country](docs/media/screenshot-torrent.png) | ![An eMule download with its people table](docs/media/screenshot-emule.png) |

<sub>Local test networks; addresses blanked out.</sub>

**More screenshots**

| | |
|:---:|:---:|
| ![A Threads profile at original resolution, carousels marked](docs/media/screenshot-threads.png) | ![A Hugging Face repository: pick a quantisation and the counter adds up its size](docs/media/screenshot-huggingface.png) |
| ![A 469 MB model downloading at 195 MB/s over several connections](docs/media/screenshot-speed.png) | ![Completed downloads keep their real names](docs/media/screenshot-downloads.png) |

▶ **[Watch the 48-second demo video](docs/media/todo-downloader-demo.mp4)** (MP4, 0.9 MB)

<sub>Content shown: NASA's public Threads account and images, the Apache-2.0
Qwen2.5 model, Hugging Face's test repositories and Godot Engine's public
Patreon posts.</sub>

---

## What is this?

A download manager in the spirit of JDownloader2 — but **without Java, without an
installer, without adware and without telemetry**. A single executable (about
18 MB on Windows) that starts instantly. A Windows installer is published
alongside it for anyone who prefers one.

It started as a tool to grab full TikTok and Douyin profiles in maximum quality,
and grew into something that handles 1000+ sites:

- **Profiles with previews** — Instagram, X, Facebook, Bluesky, Weibo, TikTok,
  Bilibili, Threads, V2PH, Patreon, Fanbox, Kemono and Coomer: analyse, see each
  file's resolution and type, and queue only what you want.
- **Video from 1000+ sites** through yt-dlp, with ffmpeg joining separate video
  and audio tracks: the best quality on offer, the one you choose, or only the
  sound as MP3, M4A or Opus.
- **Hugging Face model repositories** — the complete model ticked, alternatives
  not, gated models caught before anything is queued, several connections per
  file and resume.
- **Booru browser and artist discovery** — search by tags at original quality,
  or type a character and get the profiles that draw them.
- **Native engines** for MEGA (decrypted on your machine), BitTorrent (magnet and
  `.torrent`), the eMule network (`ed2k://`) and file hosts: MediaFire,
  Google Drive, Dropbox, GoFile, Pixeldrain, Yandex Disk, SendSpace and 1fichier.
- **A queue that survives closing the app**, a crash or a power cut, with order,
  a speed limit and a schedule.
- **LinkGrabber and browser capture** — copy a link and it is queued; a
  userscript or bookmarklet sends what the page itself loaded.
- **Spanish and English**, everywhere, including every warning and error.
- **Windows, Linux and macOS** from the same code.

---

## What's new in v2.0.0

- **The queue survives** closing the app, a crash or a power cut, torrents
  included. Half-done downloads continue where they stopped, after checking the
  server still has the same file.
- **Quality, audio only and folder** chosen before downloading a video, with your
  synced cloud folders among the options.
- **Eight file hosts with their folders**: MediaFire, Google Drive, Dropbox, GoFile,
  Pixeldrain, Yandex Disk, SendSpace and 1fichier. Pausing for hours no longer
  breaks them, because each start asks for a fresh link.
- **MEGA waits for its quota** and carries on by itself, opens a folder inside a
  shared one, and copes with very large shares. There is also an optional HTTP or
  SOCKS5 proxy.
- **A complete torrent client**: seeders and leechers with their country, file
  selection, VPN-only mode, SOCKS5 without leaks, blocklist and share ratio.
- **A Disk tab** that shows what fills a drive, hidden files included, and moves what you
  tick to the Recycle Bin.
- **An eMule tab** that searches and downloads from the eD2k network, through its
  servers and **Kad**, with nothing else installed.
- **Queue control**: speed limit, schedule, order, a warning for what you already
  downloaded, a notification at the end, and unzip.
- **Safer**: keys in the system keyring, and engines checked by SHA-256.
- **E-Hentai galleries** in the Profile grid.
- **A new icon and a Night theme.**

Details, limits and what has not been tried in the real world yet:
[`RELEASE-NOTES-v2.0.0.md`](RELEASE-NOTES-v2.0.0.md).

<details>
<summary><b>What was new in v1.9.0</b></summary>

### New

- **Kemono and Coomer** — a **Kemono** tab that searches the sites' public creator
  list by name (filtered by service, ranked by favourites), and native listing of
  any creator or post pasted into **Profile**: through the site's API, no account
  or cookies, with the site's own thumbnails, 50 posts per batch and *Load more*.
  File links are content hashes and never expire. A whole creator pasted into
  Downloads still goes through gallery-dl.
- **Threads without a browser.** A post pasted into *Profile* (or *Downloads*) is
  listed natively, whole, at original resolution and without an account: with the
  four `Sec-Fetch-*` headers of a real navigation, threads.com serves the post's
  media in the page itself. Whole profiles too, page by page: see the hotfix
  below.
- **Threads videos at maximum quality.** Meta's ready-made MP4 stops at 720p; the
  same video's DASH manifest goes up to 1080p. The app takes the best DASH video
  track and joins its separate audio with ffmpeg, without re-encoding. Without
  ffmpeg it keeps the 1080p video without audio and says so.
- **Patreon creators resolved through the API**, now that Patreon's pages sit
  behind a Cloudflare challenge; the Patreon listers read your browser session;
  and **Chromium cookies work on Linux and macOS** for the native engines.
- **Instagram errors that mean "update gallery-dl"** say so, and *Settings →
  Engines* shows how old the bundled gallery-dl is.

### Hotfix

Everything below went into v1.9.0 itself rather than a v1.9.1.

- **Kemono and Coomer downloads.** Their original-file servers have been down
  since June 2026. The app tries the original twice, remembers the outage for ten
  minutes per site, and saves the preview as `<name>_preview.jpg` (about 533×800)
  when *Settings → Kemono / Coomer* allows it, which is the default. The grid warns
  before you queue. A batch of text-only posts now says so and keeps its *Load
  more*, instead of looking like a failed listing with no way forward.
- **Bilibili works again.** Since 22 October 2026 its video pages are an empty
  shell and yt-dlp, even its nightly, fails every video. The app ships a tiny
  yt-dlp plugin, loaded only for Bilibili, that asks for the right page: tested
  at 1080p. **NicoNico** was checked end to end and now asks for ffmpeg up front.
  Known Bilibili and NicoNico errors (anti-bot 412, region lock, premium-only,
  sign-in) say what to do, and a sign-in error from any site retries with your
  cookies.
- **Weibo and Threads tiles** carry their post, author and carousel position
  (`3/9`), Weibo thumbnails are its 360-px variant instead of the original, an
  expired Weibo video is retried from its post fetching only that file, a Live
  Photo's `.mov` downloads, Threads videos are `.mp4` rather than `.jpg`, and
  Weibo with your account falls back to visitor mode when your cookies cannot be
  read.
- **Instagram and X listings** are no longer cut at five minutes, rate-limit waits
  are shown instead of looking like a hang, Instagram videos come as direct MP4s,
  and an empty Instagram list says to update gallery-dl before it blames your
  session.
- **Whole Threads profiles, natively.** A profile pasted into *Profile* is read
  to the end, 15 posts per page with a few seconds' pause between pages, straight
  into the grid as they arrive, with *Stop* and *Load more* (about 300 posts per
  batch). It repeats the query the profile page itself used, field by field as
  Threads' own site sends it, and needs no account as far as Threads shows the
  profile to visitors: measured, `@zuck`'s entire history back to July 2023 (231
  posts, 139 files) in one batch. Profiles Threads hides from visitors, or private
  ones you follow, are read with **your threads.com session** (browser cookies or
  a `cookies.txt`), and only then. The capturer stays as an alternative.
- **Facebook profiles by number listed nothing.** A `profile.php?id=…` address
  that carried anything else, such as the `&locale=es_ES` Facebook adds when you
  use it in Spanish, made gallery-dl take `profile.php` for the user name: it asked
  for `facebook.com/profile.php/photos`, which belongs to nobody, and answered an
  empty list with no error. Such addresses now reach gallery-dl with only their `id`.
  Facebook **groups** are listed too: gallery-dl has no extractor for a group, but
  it reads its photo set, so a group pasted with its number goes in as
  `media/set/?set=g.<number>` (checked with a real session: the grid fills with the
  group's photos). A group whose address uses a name says what to paste instead.
- **Pasted links keep their real names.** A Hugging Face file pasted into
  Downloads, caught by the LinkGrabber or imported from a TXT used to be saved
  under a hash (`78ac96db.gguf`), which no loader looks for. It is now saved
  exactly as the repository names it, in the repository's folder, like a file
  picked from the listing, and two `config.json` from different folders do not
  overwrite each other. Any other direct link keeps the name it carries,
  numbered like a browser does when the name is taken.
- **Pause on Linux stops the download.** gallery-dl's Python process kept going
  after Pause on Ubuntu 24.04 and later, whose `kill` ignored the process-group
  form the app used; the group is now signalled with the system call, and
  stopping a listing stops its child too.
- **Symbols that drew as empty boxes** — the Capture and Kemono tabs, the
  carousel marker, arrows such as `→` and `▸` in a hundred texts — now draw on
  every system, checked by a test against the fonts the interface really uses.
- **Smaller things:** the Hugging Face counter shows the size of what you have
  ticked as you tick it; counts of one read "1 link", not "1 links", in both
  languages; English captions no longer carry a Spanish word; the sidebar's
  status no longer overlaps the navigation in a short window; security updates
  of the TLS stack (rustls, rustls-webpki, webpki-roots) and tokio.

The full list, with the reasoning behind each change, is in
[`RELEASE-NOTES-v1.9.0.md`](RELEASE-NOTES-v1.9.0.md).

</details>

<details>
<summary><b>Earlier releases</b> (v1.6.0 – v1.8.8)</summary>

**New in v1.8.5:**

- **Hugging Face model repositories** — paste one into the Profile tab and its files are listed with their sizes, for you to pick from. A model is not one file: `Qwen/Qwen3-32B` is seventeen shards plus the config, the tokenizer and the index, and without that index nothing loads. The complete model comes ticked; the README and the licence do not. Gated repositories are detected before anything is queued, and **each file keeps its own name**, so ComfyUI and the rest find what they expect.
- **Several connections per file** — what a browser will not do. Only on heavy files, and only where the server *proves* it supports ranges by answering a one-byte probe with a `206`. Anything else takes the single-connection path exactly as before, and a `.tdseg` file lets a segmented download resume where it stopped.
- **Profiles stop hiding posts** — gallery-dl ships reposts, quoted posts, pinned tweets, liked posts and Weibo "movie" videos turned off, and logs each skip at `debug`, so a Weibo repost listed as `[]` with exit code 0 and an empty stderr. All of them are on now, on both the listing and the download path.
- **AI model weights are no longer saved as `.mp4`** — `url_extension` capped extensions at five characters and `safetensors` is eleven, so it was never recognised. Paths now allow twelve; the query stays at five, where X's `format=` lives.
- The file name is shown in the grid instead of hidden in a tooltip, sizes above a gigabyte read as `GB`, and the build script names the test that failed.

**Also in v1.8.0:**

- **Discover artists** — type a character and the app answers with the *profiles that draw them*, ranked by how often, with sample thumbnails and one click to the queue. It builds no index: it queries **four boorus** live and merges what they know. The Moebooru pair (yande.re, Konachan) supply the `source` field, which points back at the artist's original post on X, Pixiv, Patreon or Fanbox — measured on 300 posts, 299 carry one. The Danbooru pair supply the artist's *name*, which unlocks their artist database and with it the Chinese networks; **AIBooru is the only one of the four that catalogues AI-generated work**, so without it those artists cannot appear at all.
- **One artist, all their houses** — `siino13` on Fanbox and `Siino_13` on X are merged into a single entry with both addresses. When a Fanbox needs a plan you do not have, their X is right underneath.
- **Patreon, Fanbox and Pixiv** — creators, single posts, collections, and `patreon.com/home` for every subscription at once. Fanbox is browsed with previews; Pixiv is downloaded whole, because its extractor needs an OAuth token rather than cookies.
- **X videos have thumbnails again** in the profile grid, paired with their poster instead of shown as a separate file.
- **A background slideshow** — folders and subfolders, random or sequential, one to sixty minutes, with a crossfade. Off by default.
- Patreon's long post titles no longer break Windows downloads, and the queue now shows the command that failed.

**Also in v1.7.0:**

- **X (Twitter), Facebook and Bluesky profiles** — browsed with previews, like Instagram: analyze, see each file's resolution and type, and queue only what you want.
- **Threads, at full resolution** — no extractor covers it anywhere, and Meta signs its CDN links so a thumbnail cannot be rewritten into the original. A post pasted into *Profile* is read natively, without signing in: the page itself carries its media when requested the way a browser navigates. Of a profile, Threads shows visitors only its first posts; for the whole profile, the userscript reads the responses the page receives in your own browser session and sends them to the same Profile grid.
- **Routing now compares hosts, not substrings** — `x.com` is inside `linux.com`, `netflix.com` and `vox.com`, so adding X meant fixing the routing first.
- **A Supported sites panel** in the Profile tab, in your language: which sites give a grid, which need a session, which are not supported.
- **A Stop button for the listing** — and *Clear list* now stops it too, killing the process instead of leaving it working for a list you just emptied.

**Also in v1.6.7:**

- **Capture a single Douyin or TikTok post** — a button on the post itself, installed once as a userscript or a bookmarklet.
- **A Windows installer**, published alongside the portable executable, with terms of use shown for acceptance.
- Douyin video downloads fixed, CJK titles on Arch-based systems, engine detection that can no longer hang.

**Also in v1.6.2 and v1.6.0:**

- **Native MEGA.nz public-link downloads** — decrypted on your machine, resumable, and verified against MEGA's own file MAC before the download is considered complete.
- **Preview grids for Instagram, Weibo, TikTok, Bilibili and V2PH** — analyze a profile, see the actual photos and video covers, and queue only the ones you want.
- **Native V2PH extractor** — full albums and whole model profiles, in original quality, with no external engine, plus a browser-side script for when the site pushes back.
- **Sign-in from Settings, native Firefox cookie reading and a User-Agent field** — three ways to give the application a session, and honest documentation of what each one cannot do.

**Also in v1.8.8:** a release about **telling the truth when something fails**. Every fix below started
as a silent symptom — a blank grid, an empty list, a green "all good" next to a 403
— and the work was as much about making the failure legible as about repairing it.

#### Booru sites: identify, don't impersonate

Danbooru's API help asks clients to send an identifying `User-Agent` and says, in
as many words, *don't impersonate browsers*. Until now they were sent a Chrome
`User-Agent` over Python's TLS fingerprint — not a convincing disguise but a
contradiction. Danbooru, AIBooru and e621 now receive
`TodoDownloader/<version> (user <name>)` and **no browser cookies at all**.

That last part was the actual bug. A stale `cf_clearance` in a `cookies.txt` is
worse than no cookie: it presents an invalid credential and earns a rejection,
where a clean request walks in. The Linux build listed both sites fine *because*
no cookies were configured there.

The same rule applies to their CDNs. `cdn.donmai.us` was returning **403 on every
thumbnail** — on Windows and Linux alike — for exactly this reason.

#### Per-site API keys

*Settings → Booru accounts* now holds one credential pair **per site** instead of
one global pair, with a direct link to each site's key page. Danbooru, AIBooru and
e621 give one away free; it lifts the anonymous pagination and tags-per-search
caps. Existing Gelbooru credentials migrate automatically on first run.

Keys go to a temporary config file that gallery-dl reads and that is deleted
afterwards — never to the command line, where any process listing would expose
them. `BooruCred`'s `Debug` prints `<hidden>` in place of the value, and a unit
test asserts it.

#### Layered diagnostics

Two buttons that turn "it didn't work" into evidence:

- **📡 Test the connection** resolves the host, then tries **IPv4 and IPv6
  separately**, then TLS, then HTTP — so DNS filtering, a dropped port, a
  certificate problem and an HTTP rejection stop looking identical.
- **🔍 Retry with details** re-runs the same request with `gallery-dl -v` and
  shows its HTTP log. Cookies and `Authorization` are redacted to their header
  name: you can see *that* they were sent, never their value. Safe to paste into
  a bug report.

Both read the subprocess **as it writes**. An earlier attempt used `output()`,
which waits for the process to exit — and so discarded the very log it existed to
collect whenever the thing hung.

#### Force IPv4

*Settings → Network*, off by default. Cloudflare-fronted sites publish IPv6 and
Windows tries it first; with no IPv6 route the connection times out **without ever
reaching the site**, which is why the failure carried no error at all. Browsers
hide this by racing both families (RFC 8305); `requests` and `reqwest` do not.

#### Patreon collections

`patreon.com/collection/<id>` returned an empty list with exit code 0. gallery-dl
derives the campaign id from the collection's *thumbnail URL* and sends
`filter[campaign_id]=` empty when that fails, which Patreon answers with `400`.

Collections are now resolved through the **creator route** instead: the campaign id
is read from `/api/collection/<id>` — from the JSON:API relationship first, falling
back to any `/campaign/<n>/` in the body — and the request is reissued as
`patreon.com/id:<campaign>?filters[collection_id]=<id>`, which carries the filter
gallery-dl left blank.

#### Thumbnails

- **Previews no longer download the original.** `thumbnail_url` was missing from
  the candidate keys, and Patreon nests its cover inside a `thumbnail` object — so
  a multi-megabyte PNG was fetched to paint a 180 px cell. With 127 items that is
  the difference between seconds and minutes.
- **Thumbnail events now carry the listing epoch.** They only carried an index, and
  an index means nothing on its own: a preview arriving late from a previous
  listing was painted over item 7 of the new one. The result was a grid with one
  creator's dates and another's images.
- A failed thumbnail **says why** — host and reason — instead of leaving a blank
  cell. Each request has its own 8 s deadline.

#### Artist discovery now reads four boorus

The artist base was two hard-written blocks — one for yande.re, one for the
Danbooru pair. It is now **two tables**, `BOORUS_MOEBOORU` and `BOORUS_DANBOORU`,
for the same reason `booru::SITES` is one: adding a source has to be one line, not
forty. Konachan came in that way, without touching the parser.

The artist *profile* lookup was also pinned to `danbooru.donmai.us`. It now asks
Danbooru first and **AIBooru second**, stopping at the first that answers — which
matters because an AI artist *cannot* be in Danbooru's database, so those rows
came back with a name and no links at all. Ordinary artists cost no extra request.
The Moebooru pair are deliberately not queried for profiles: they expose a
`source` per image, not a record per artist.

#### Smaller things

- A Weibo or Bilibili **search** URL pasted into *Profile* now explains that a
  search is not a profile, instead of `Unsupported URL`. No extractor can
  enumerate one.
- Examples grew to **70 booru tags** and **57 Chinese names** for Weibo and
  Bilibili searches, sourced from Danbooru's wiki and 萌娘百科 rather than from
  memory. Two ordering rules are documented in the code: Danbooru writes Japanese
  names surname-first and Western names as written, which is why
  `alisa_mikhailovna_kujou` is not `kujou_alisa_mikhailovna`. A name that is
  *correct* is not necessarily the one people type — Alya's full transliterated
  name returns nothing on Weibo, and that measurement is recorded next to the
  entry so nobody re-adds it from an encyclopedia.

</details>

---

## Features

### Downloading

- **Universal**: direct file links over native HTTP, and pages from 1000+ sites (YouTube, TikTok, Instagram, X, Reddit, Twitch, Weibo, Bilibili…) through the built-in engines.
- **File hosts, resolved natively.** MediaFire, Google Drive, Dropbox, GoFile, Pixeldrain, Yandex Disk, SendSpace and 1fichier pages are resolved in pure Rust — no extra binary, no Python — and downloaded through the native HTTP engine, with the real file name. A shared folder becomes one row per file and keeps its subfolders. The queue stores the page, not the direct link, which most hosts let expire within hours: a paused download asks for a fresh one and carries on. Google Docs, Sheets and Slides come as .docx, .xlsx and .pptx. Anything behind a password, a captcha or a paid account is left alone and says so. For hosts that actively fight scrapers (Bunkr, Cyberdrop…), an **optional** cyberdrop-dl engine can be installed from Settings; it's the only thing here that pulls in Python, and only if you choose to.
- **MEGA.nz public links, natively.** Public file and folder links are downloaded by an engine compiled into the binary — no MEGAcmd, no browser automation, no helper executable. MEGA never sees your decryption key: it lives only in the URL fragment, so the file is decrypted **on your machine** while it streams to disk. Full `.part` resume works because AES-CTR is seekable, and every download is checked against MEGA's own file MAC before the final filename is created — a corrupt or truncated transfer never appears as a completed file. A folder link expands into one queue row per file, each with its own progress, pause and error. **Account login is not supported and no MEGA credentials are ever requested or stored.**
- **Quality or only the sound.** Before a video is queued, choose a maximum resolution, MP4, or the audio alone as MP3, M4A or Opus. YouTube needs a JavaScript engine to offer every quality: Node or Bun are used if present, and Deno installs from Settings.
- **MEGA's quota, waited out.** When the free data of your connection runs out, its downloads wait for the time MEGA states and carry on where they were.
- **Native BitTorrent** (magnet + `.torrent`) in its own **Torrent** tab, built on [librqbit](https://github.com/ikatson/rqbit) (Rust, Apache-2.0; the changes made to it are listed in [`vendor/CAMBIOS.md`](vendor/CAMBIOS.md)). No external client and no ads: it compiles into the single binary. It lists **every seeder and leecher** with country, program and speeds; others see you as *Todo Downloader*, the program, never a personal name; lets you **pick files**; and has the privacy options a torrent client should: **only through your VPN** (cut if it drops), SOCKS5 without leaks, a blocklist, and switches for DHT, trackers, local discovery, incoming connections and UPnP. Downloading also shares, up to the ratio you set, and the tab says so.
- **eMule network** in its own **eMule** tab, with a client written for this app: search the eD2k servers, download from several people at once with every part verified, resume and share back. No eMule or aMule needed. It also asks **Kad**, the network that needs no servers. It has no protocol encryption.
- **Queue control**: a speed limit for the whole queue, a schedule, *this one first*, a warning for links you already downloaded, a notification when it ends and unzip on completion.
- **Optional proxy** (HTTP or SOCKS5) for the app, yt-dlp and gallery-dl, with a test button. Only you switch it on.
- **Always maximum quality.** For ByteDance images (TikTok/Douyin) it detects the CDN's `~tplv-` processing template — which applies watermarks and downscaling — and requests the unprocessed original first. The difference is real: from a recompressed thumbnail to **2160×2880, watermark-free**.
- **Adaptive video quality**: with ffmpeg installed it merges separate video and audio streams (1080p+ on YouTube); without it, it falls back to the best pre-merged file instead of failing.
- **Bilibili tuned for maximum bitrate.** Bilibili publishes every resolution twice — once in AVC, once in HEVC — and the AVC stream often carries far more bitrate (4174k vs 2503k at 1080p). The format sorter prefers resolution, then fps, then bitrate, ignoring the default codec preference. Note that 720p and above require cookies, and 4K / 1080p60 additionally require a premium (大会员) account.
- **Several connections per file** (1–8, four by default), which is what a browser will not do: one file is split into ranges and fetched in parallel. Only on heavy files by extension, and only where the server *proves* it supports ranges — a one-byte probe must come back `206` with a `content-range`, because a server that advertises ranges and ignores them would return the whole file to every thread and quietly corrupt the result. Everything else, images included, takes the single-connection path exactly as before. A segmented `.part` has holes, so a `.tdseg` file records each segment's cursor and lets it resume.
- Queue with **concurrent downloads** (1–8), per-file and global progress and speed.
- **Real pause and resume** using HTTP Range over `.part` files. Pause also terminates engine subprocesses and their whole process tree — yt-dlp and gallery-dl are PyInstaller bundles that run Python in a grandchild process, so killing only what you spawned leaves an orphan downloading.
- **Resumable galleries.** gallery-dl keeps an archive of what it already fetched, so when a site cuts you off halfway through a 400-post profile, *Retry* picks up where it stopped instead of starting over and hitting the same wall forever. Clearable from Settings.
- Exponential backoff retries and per-site request spacing — Instagram gets 6–12 s between requests, everything else 1.5 s.

### Disk: what takes up the space

A **Disk** tab, written for this app, that looks at a whole drive or a folder — hidden
files included — and shows what fills it: a list by folders, a **map** where each file is as
big as the space it takes, the biggest files, and the total by type. Scanning changes nothing.

![The Disk tab: folders with the space they take, and a map with every file](docs/media/screenshot-disk.png)

- **Deep scan** (Windows, NTFS): reads the drive's index (the MFT) in one go instead of
  opening every folder, so it also sees what Windows will not let you open, such as files
  already deleted that some program still holds. A second copy of the program does it with
  administrator permission, only reads, and closes.
- It tells you **how much is in use that the scan could not see**, instead of leaving you
  guessing.
- **Deleted, but the space did not come back?** The deep scan says how much is held by files
  a program still has open, and offers the full restart that frees it (*Shut down* may not).
- **Remove what you tick**: it goes to the Recycle Bin, after a confirmation that lists it.
  The app itself never deletes for good. If something cannot be moved, it says why and,
  on Windows, which program has it open.
- Windows itself, installed programs and your main folders cannot be ticked; it explains the
  right way to remove each one and, on Windows, a button opens it (*Settings → Apps*, *Storage*,
  *System Protection*…).
- Optional entry in the Windows right-click menu for folders and drives.

### Booru browser

A dedicated **Booru** tab for Danbooru, Safebooru, AIBooru, yande.re, Konachan, e621 and Gelbooru. Search by tags, review results as a **thumbnail grid**, click to select, and queue only what you want — always the **original file**, downloaded through the native HTTP engine with resume.

- Filter locally by **minimum width** and **rating** without re-querying the site.
- Each tile shows resolution (highlighted when ≥1920 px), format and file size.
- Pagination, select-all/none, and thumbnails carried through to the download queue.

Listing uses `gallery-dl -j`, which dumps metadata **without downloading**. Danbooru, Gelbooru and Moebooru all expose different, shifting APIs; gallery-dl already maintains an extractor per site, so reimplementing them in Rust would be permanent maintenance for no gain. Parsing is deliberately tolerant — field names differ per site (`image_width` vs `width`, some booru APIs return integers **as strings**, e621 nests them under `file`).

> **Gelbooru requires API credentials** (`AuthRequired` without them). Add them in *Settings → Booru accounts*; the key field is masked.

**Danbooru, AIBooru and e621 are asked to their faces, not impersonated.** Danbooru's own API help asks clients to identify themselves and says, in as many words, *don't impersonate browsers*. Until v1.8.5 the app sent them a Chrome User-Agent over Python's TLS fingerprint — not a convincing disguise but a contradiction, and plausibly the reason Cloudflare answered 403 to a request that worked fine in a browser. It now sends `TodoDownloader/<version>` with your username, and no browser cookies at all.

Those three give out a **free API key** on your profile page. It is optional, but with one the anonymous page cap and tags-per-search cap disappear, and there is no `cf_clearance` cookie to re-export every half hour. Keys go to a temporary config file, never to the command line, and never appear in diagnostics.

### Kemono and Coomer

A **Kemono** tab and native support in the **Profile** tab for `kemono.cr` and `coomer.st` (their old `.su` and `.party` domains are recognised and rewritten).

- **Search creators by name** — the site publishes its whole creator list (about 108,000 entries, 3.4 MB on Kemono, 5.9 MB on Coomer); it is fetched once per session and searched in memory, filtered by service (Patreon, Fanbox, Fantia, Gumroad, Boosty, SubscribeStar, DLsite, Discord; OnlyFans, Fansly, CandFans on Coomer) and ranked by how many users favourite them. One click opens the creator in the Profile grid.
- **A creator or a single post pasted into Profile** is listed through the site's public API — **no account, no cookies** — with the site's own thumbnails, 50 posts at a time, newest first; *Load more* fetches the next 50. Optional `?q=` and `?tag=` filters in the URL (or the two fields in the Kemono tab) are passed straight to the API.
- **File links do not expire**: they are content hashes, so the usual "download soon" warning is not shown. Files go through the native HTTP engine with resume and several connections.
- A **whole creator pasted into Downloads** is fetched in one pass by gallery-dl, which has had a Kemono extractor for years. Discord servers also go that way.

Why not gallery-dl for the grid: its listing walks the creator from start to end in one pass (a 542-post illustrator is twenty thousand tiles at once), starts a Python interpreter per run, and carries no thumbnails. The API answers a page in under a second. One quirk is worth knowing: the API requires `Accept: text/css` and answers 403 with a message saying so to anything else. gallery-dl sends the same header.

### Hugging Face model repositories

Paste a repository address into the **Profile** tab and pick from the file list.
A model is not one file: `Qwen/Qwen3-32B` is seventeen shards of nearly 4 GB
each plus `config.json`, `tokenizer.json`, `vocab.json`, `merges.txt` and
`model.safetensors.index.json` — twenty-two copy-and-pastes from the site, and
the classic mistake of sixty gigabytes of weights with no index to load them.

The tree comes from Hugging Face's own open API, which needs no token:
`api/models/<repo>/tree/main?recursive=true`. Above the grid you get
`32 files, 51.8 GB in total; 29 come ticked (51.8 GB)`, and the grid's counter
reads `29 / 32 · 51.8 GB` and follows every tick, because thirty-two file names
do not tell you whether what you marked is four gigabytes or sixty.

- **The complete model comes ticked**: weights plus config, tokenizer and index.
  Out go the README, the licence and the card images. The rule works by
  exclusion, not inclusion — every architecture invents its own config files, so
  a whitelist would fall short every couple of months.
- **Alternatives are not ticked**, and only where that is objective: the same
  weights in `.bin` and `.safetensors` (only the second), and several GGUF
  quantisations (none — you pick one). A subdirectory is deliberately *not*
  treated as a variant: in a diffusion model `transformer/`, `text_encoder/` and
  `vae/` are components and all three are needed.
- **Each file keeps its own name.** `hunyuanimage2.1_refiner_fp8_e4m3fn.safetensors`
  is saved exactly like that, because that is what ComfyUI looks for in its own
  `models/` subfolder. The same goes for a single file's link pasted into
  Downloads: it lands in its repository's folder under its exact name. The folder is prefixed only where two files in the
  repository share a name — a diffusion model has a `config.json` in three of
  them.
- **Gated repositories are caught before anything is queued.** Hugging Face lets
  you list the files but will not serve them; without the check, fifty rows
  would fail one by one with a 403 that never mentions the licence.
- **An access token is optional**, in *Settings → Hugging Face*. Public models
  download without it, but Hugging Face's own response asks for one for higher
  rate limits and faster downloads. It travels in the `Authorization` header,
  only to `huggingface.co` and `hf.co`, never on the command line and never in a
  diagnostic.

Large files are fetched over **several connections at once**, which is what a
browser will not do — see *Downloading* above.

### V2PH albums and profiles

Paste a V2PH album or model URL into the **Profile** tab and pick what to
download from the preview grid. The extractor is written in Rust: the site
serves plain server-rendered HTML with the original image URLs in the markup,
so no external engine, browser automation or Python is involved.

- An album is split into pages of ten photos; all of them are walked, so a
  38-photo album lists 38 photos.
- On a model, agency, category or country page, each grid page is one complete
  album.
- **Past the tenth photo of an album V2PH requires a session.** Point
  *Settings → Cookies* at a `cookies.txt` exported from a signed-in browser.
- V2PH also limits **how many albums an account may open per day**. Nothing in
  the application can raise that; already-opened albums can be revisited freely.

If the site starts answering `403` — it rate-limits bursts, and an analysis is
several requests — the **Capture** tab has a V2PH script that does the listing
from inside your own browser instead. See below.

### Capturing links

- **LinkGrabber**: watches the clipboard and queues URLs as you copy them, just like JDownloader.
- **Profile view with previews**: paste a profile URL, analyze it, and pick what to download from a **thumbnail grid** instead of a list of titles. TikTok and Bilibili show each post's cover; Instagram and Weibo show the real photos and video covers with resolution, position in the carousel (`3/10`), format and date. Pinterest and similar sites are still downloaded whole — no extractor exposes a listing worth previewing.
- **Browser capture (Click'n'Load)**: a local HTTP receiver accepts links captured by a script running inside the page itself. This solves what no external tool can, because the script inherits your session, your address and your browser's own TLS fingerprint. Scripts are provided for:
  - **Douyin** profiles, which no extractor can enumerate.
  - **TikTok** profiles, as an alternative to the API path.
  - **V2PH**, for when the site rate-limits the application. The browser walks the album and hands the URLs over; downloading is unaffected because the image CDN is not the part that pushes back.
  - **Threads**, as an alternative: posts and whole profiles are read natively from *Profile*, but the script reads what the page already received in your own session — the largest entry of `image_versions2.candidates` and `video_versions` — and sends it to the **Profile** grid with its real resolution, for when Threads stops serving the application. Best installed as a **userscript**: it then hooks in before the page requests anything, and reaches the application on Chrome and Vivaldi.
  
  Chrome blocks pages from reaching `127.0.0.1`, so there the script falls back to saving a JSON file you import from *Downloads → Import TXT/JSON*. Firefox delivers directly.
- TXT/JSON import and drag-and-drop onto the window.

### Built-in engines

They install **with one click from Settings**, downloading the official binary from GitHub Releases. No Python, no pip, no PATH setup.

| Engine | Purpose | Source |
|---|---|---|
| **yt-dlp** | Video pages (1000+ sites) | `github.com/yt-dlp/yt-dlp` |
| **gallery-dl** | Galleries, carousels and image profiles | `github.com/gdl-org/builds` |
| **ffmpeg** | Merging video+audio for maximum quality | `github.com/yt-dlp/FFmpeg-Builds` |
| **Deno** *(optional)* | Every YouTube quality, if you have no Node or Bun | `github.com/denoland/deno` |
| **cyberdrop-dl** *(optional)* | Hard file hosts: Bunkr, Cyberdrop… | installed via `uv` (needs Python) |

The file hosts listed above need **no engine at all** — they're resolved natively in Rust. cyberdrop-dl is the only optional, Python-based engine, off by default.

Each download is compared with the SHA-256 its project or GitHub publishes, and then run. If either fails it is not installed, and the engine you had stays.

### Interface

- **Four themes**: *Classic* (dark with pink accent), *Night* (near-black and violet, with its own app icon), *Sober* (slate grey, understated — for shared screens) and *Hot Pink* (vivid pink with soft background glows). Switchable instantly, no restart.
- **Custom background image** for the main panel, with independent **strength** and **gaussian blur** sliders. The sidebar deliberately stays solid so the menu is always readable.
- Dark theme, sidebar navigation, stat cards and an animated *gloss* hover effect that picks up the active theme's accent.
- **Thumbnails in the queue.** Posts captured from TikTok or Douyin show their cover art next to the filename, fetched lazily and only for rows actually on screen.
- **Magnet link handler**: register the app so clicking a magnet in your browser adds it straight to the Torrent tab. If the app is already open, the link goes to that window instead of spawning a second one.
- **Middle-click autoscroll**, like a browser: click the wheel to anchor, then distance from the anchor sets direction and speed.
- **Live cookie indicator** in the sidebar. The app disables unreadable cookies automatically, and without this you had no way of knowing you were downloading anonymously.
- Errors explain themselves: a raw `401 Unauthorized` from Instagram becomes *"enable cookies in Settings and press Retry"*, with the original message underneath.
- **English and Spanish**, with automatic system-language detection and hot switching.
- CJK font support: Chinese, Japanese and Korean titles render correctly.

## Installation

### Prebuilt binaries (recommended)

Download the one for your system from [**Releases**](../../releases):

| System | File |
|---|---|
| Windows 10/11 | `todo-downloader-windows-x86_64.exe` |
| Linux | `todo-downloader-linux-x86_64` |
| macOS Apple Silicon | `todo-downloader-macos-aarch64` |
| macOS Intel | `todo-downloader-macos-x86_64` |

> [!NOTE]
> **The Apple Silicon file arrives a little after the others**, because it is built
> apart. If a release does not have it, GitHub had no Mac free: use the Intel one
> through Rosetta 2 (not tested), or [build it from source](#building-from-source).

On Linux and macOS, make it executable: `chmod +x todo-downloader-*`

Verify your download with the `.sha256` file that accompanies each binary:

```bash
sha256sum -c todo-downloader-linux-x86_64.sha256
```

### Building from source

You need [Rust](https://rustup.rs). On Linux, also:

```bash
sudo apt install libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
                 libxkbcommon-dev libxkbcommon-x11-dev \
                 libwayland-dev libgl1-mesa-dev libegl1-mesa-dev \
                 libssl-dev pkg-config
```

> GTK is not required — file dialogs use the XDG Desktop Portal.

```bash
git clone https://github.com/AcidClawX41/todo-downloader
cd todo-downloader
cargo build --release
```

The binary lands in `target/release/`.

Run the tests first if you are changing anything:

```bash
cargo test
```

## Getting started

1. Open the app, go to **Settings** and install **yt-dlp**, **gallery-dl** and **ffmpeg** (one click each).
2. Pick your download folder.
3. Then use whichever path fits:

| I want to… | How |
|---|---|
| Grab a single video | Copy the URL — the LinkGrabber picks it up automatically |
| Choose its quality, or only the sound | **Add links** → paste it → choose |
| Grab a TikTok profile | **Profile** tab → analyze → select → download |
| Grab an Instagram/Weibo profile | **Profile** tab → downloaded whole via gallery-dl |
| Grab a Douyin profile | **Capture** tab → copy script → paste into the browser console (F12) |
| Grab a Threads post | **Profile** tab → paste `threads.com/@user/post/…` → analyze (no account needed) |
| Grab a whole Threads profile | **Profile** tab → paste `threads.com/@user` → analyze; *Load more* for profiles over ~300 posts |
| V2PH keeps returning 403 | **Capture** tab → V2PH script → paste into the album's console |
| Grab a Bilibili channel | **Profile** tab → paste `space.bilibili.com/UID/video` → analyze |
| Browse and grab booru art | **Booru** tab → pick a site → tags → select thumbnails → queue |
| Download a torrent / magnet | **Torrent** tab → paste the magnet or pick a `.torrent` |
| Search or download from the eMule network | **eMule** tab → search, or paste an `ed2k://` link |
| Click magnet links in the browser | **Settings** → *Open magnet links with Todo Downloader*, then pick it in Windows *Default apps → MAGNET* |
| Grab a MediaFire / Drive / Dropbox / GoFile / Pixeldrain… link | Copy it, or paste it in Downloads — folders become one row per file |
| Grab from Bunkr / Cyberdrop | Install cyberdrop-dl once in **Settings**, then paste the link |
| Queue a list of links | **Add links** or **Import TXT/JSON** |

### About cookies

The native engines can read **Firefox's** cookie database directly, so V2PH
and the Patreon listers (a creator, a post, a collection) work with *Use
browser cookies* selected — no manual export. Until October 2026 the Patreon
listers only read a `cookies.txt`, so with the browser option alone they ran
without a session and a paid post you already had access to came back as
"locked by tier". Firefox stores
cookies unencrypted; Chromium browsers tie them to your Windows account (and,
since Chrome 127, to the browser process itself), so for those a `cookies.txt`
is still required. Only cookies whose domain matches the site being fetched are
ever sent, compared structurally so that `v2ph.com.attacker.net` is not treated
as `v2ph.com`.


Some sites (Instagram, Douyin, Weibo, Bilibili above 480p, age-restricted content) require a signed-in session. **Instagram in particular will not list a full profile without one** — it serves the first few dozen posts anonymously and then returns `401 Unauthorized`.

Cookies are sent **only where they are needed**. Public content is tried anonymously first, and your session is attached on retry only if the site actually asks for it. This is not just hygiene: sending account cookies to a public YouTube video makes yt-dlp switch to a client that demands a PO Token, and without one *every* format is dropped and the download dies with `Requested format is not available`. Instagram, Weibo and the social networks still get cookies from the first request, because they list nothing without a session.

> ⚠️ **Chrome 127+, Edge, Brave and Opera encrypt cookies with App-Bound Encryption**: no external tool can read them, not even with the browser closed. This is not a bug in this application.

Two alternatives that do work:

1. **Firefox** — not affected. Sign in there, then Settings → Cookies → `firefox`.
2. **A `cookies.txt` file** (most reliable) — export it with an extension like *Get cookies.txt LOCALLY* and select it in Settings. Works with any browser, ignores the encryption entirely, and takes priority over browser extraction.

Check the sidebar: it reads **● cookies enabled** or **○ no cookies**. If it flips back to grey on its own, the cookies could not be read.

If a site still rejects a valid session, check whether a **VPN** is involved. Sign in and download from the same IP — Instagram invalidates sessions that jump between addresses.

## Known limitations

Being upfront about these:

- **Douyin profiles cannot be enumerated** by yt-dlp or gallery-dl — no profile extractor exists for that site. That is precisely why the **Capture** tab exists: it solves the case from inside the browser.
- Direct CDN links **expire within hours**. If you capture thousands of files, the earliest ones may expire before their turn comes. Download in batches.
- Pause terminates the engine subprocess tree within ~150 ms, so a half-written file may be left behind. For galleries the archive records what completed, so resuming continues cleanly.
- **Instagram is the most hostile site supported.** Even with valid cookies it may return `401` mid-profile — there are long-standing upstream issues about it. The resumable archive is a mitigation, not a cure: retry in batches. Heavy scraping can also get an account flagged, so use one you don't mind risking. Instagram also **changes its API every few weeks** and gallery-dl follows (six Instagram fixes between 12 September and 17 October 2026): a `KeyError`, `TypeError` or GraphQL `400` is almost always an outdated binary, not your cookies. *Settings → Engines* shows how many days old the bundled gallery-dl is and has an *Update to latest* button; the error hint now says so too.
- **Patreon's web pages sit behind a Cloudflare challenge** (`403 Just a moment…`) for anything that is not a browser, which is where gallery-dl used to look up a creator's campaign id and where it re-resolved a single post. The app now resolves creators through `/api/campaigns?filter[vanity]=`, lists them through the API, hands gallery-dl the `id:<campaign>` form for whole-creator downloads, and refreshes an expired CDN link of a post through the API instead of the page. Creators that closed their page return nothing, which is the truth, not a failure.
- The binary is **not code-signed**, so SmartScreen or your antivirus may warn about it. It's a reputation-based false positive — the hash and the full source are published here.
- Automatic ffmpeg installation is Windows-only; on Linux and macOS use your package manager.
- **Reading cookies straight from the browser only covers Firefox**, whose cookie database is unencrypted. It also only sees cookies **with an expiry date** — session cookies live in memory and are never on disk, so a login that issues one cannot be picked up this way by any external tool. Use a `cookies.txt` in that case. Chromium browsers are unreadable on Windows (App-Bound Encryption); on Linux and macOS yt-dlp and gallery-dl can read them, with a Keychain prompt on macOS.
- **V2PH gates its login page behind Cloudflare**, so the in-app sign-in cannot work there and says so. Album pages are not challenged; a `cookies.txt` is the supported route.
- **Torrents have no protocol encryption**, and on Windows the VPN-only guard needs about a second to notice that the VPN dropped.
- **eMule has no protocol encryption, AICH or compression.** Kad is only asked: the app does not route or store anything for others there, people behind a closed port are not reached through it, and it is off with a proxy, which UDP would bypass. `ed2k://` links in the browser are not registered: paste them.
- **Countries come from who an address is registered to**, in a table as recent as the version you use. Behind a VPN you see the VPN's country, and an address that is not in it shows "—".
- Torrent and eMule open a listening port while in use, and your firewall may ask the first time. Torrent has a switch to refuse incoming connections; with a proxy neither opens one.
- **The queue's speed limit is approximate for yt-dlp and gallery-dl**, which are separate programs. The schedule and that limit do not cover Torrent or eMule, and the app has to be open.
- **Cloud folders work through the cloud's own desktop program**; the app does not sign in to any cloud.
- **A Hugging Face repository with several precision variants in one folder ticks all of them.** `Comfy-Org/Qwen-Image_ComfyUI` offers eight diffusion models — bf16, fp8_e4m3fn, fp8_hq, fp8mixed, nvfp4 — and only the `.bin`-vs-`.safetensors` and GGUF cases are recognised as alternatives. That listing marks around 260 GB. Use *Select none* and pick.
- **Multi-connection downloads apply only where the server proves it supports ranges**, and only to heavy files. If a host rate-limits you for opening several, set connections per file to 1.
- **Bilibili and NicoNico require ffmpeg**, always — both serve video and audio as separate streams that must be merged. The app says so explicitly instead of letting yt-dlp fail cryptically. Bilibili also returns HTTP 412 if channel pagination goes too fast, or to connections its anti-bot control distrusts; requests are spaced out, and a signed-in session usually helps. Bilibili's video pages need the app's yt-dlp plugin since its site change of 22 October 2026, until yt-dlp catches up.
- **Threads profiles hidden from visitors need your threads.com session**, and the app uses it only when Threads shows visitors nothing: a Meta session used outside the browser is the kind of activity Meta watches. That request mirrors Threads' own site field by field, but it could not be tested against a real account while it was written; if it fails, the notice says why and the capturer reads from your browser. Profiles are read 15 posts per page with pauses of a few seconds, so a very large one takes a while.

## Architecture

```
assets/           App icons (.ico embedded in the Windows .exe; iconos/ for the window and menu), country table and flags
build.rs          Embeds the icon and version metadata into the Windows binary
src/
├── main.rs       UI (egui) + download engine (tokio/reqwest)
├── anadir.rs     "Add links": quality, sound only, folder (calidad.rs, nube.rs)
├── control.rs    Slots by order, schedule, history, unzip (control_ui.rs, limite.rs, avisos.rs)
├── red.rs        Proxy
├── llavero.rs    Keys in the system keyring
├── motores.rs    Engines: download, SHA-256 check, safe replacement (motor_js.rs: Deno, Node, Bun)
├── novedades.rs  Notice of a new version
├── gallery.rs    Gallery listing for the Instagram/Weibo preview grid
├── hf.rs         Hugging Face repository listing: URL classification, tree, file naming
├── hosters/      Native resolvers for file hosts (MediaFire, Drive, Dropbox, GoFile…)
├── v2ph.rs       Native V2PH album and profile extractor (plain HTML, no engine)
├── cookies.rs    Reads Firefox's cookie database for the native engines
├── mega/         Native MEGA.nz engine: link parsing, crypto, API, folders, download
├── booru.rs      Booru search over gallery-dl's JSON dump, tolerant across APIs
├── torrents.rs   BitTorrent engine facade over librqbit (magnet + .torrent); torrents_ui.rs is the tab
├── emule.rs      eD2k search; emule/ is the client and emule_ui.rs the tab
├── paises.rs     Country and flag of an address, from a table inside the app
├── icono.rs      The icon that goes with each theme
├── i18n.rs       EN/ES translations — adding languages is trivial
├── receiver.rs   Local HTTP receiver (Click'n'Load), 127.0.0.1 only
├── cola.rs       The queue on disk (SQLite): survives closing, a crash or a kill
├── threads.rs    Threads posts and whole profiles, read natively: the page, then its own query page by page
├── ehentai.rs    E-Hentai galleries: what its API and pages say (ehentai_red.rs does the network side)
├── ytdlp_plugins.rs  yt-dlp plugin written and loaded for Bilibili's new page paths
└── scripts.rs    Browser console scripts (TikTok, Douyin, V2PH, Threads) with an on-page HUD
vendor/           librqbit with four small changes (vendor/CAMBIOS.md)
tools/paises/     Rebuilds the country table and the flags
```

**Stack**: [egui/eframe](https://github.com/emilk/egui) for the UI (GPU-accelerated, pure Rust), [tokio](https://tokio.rs) + [reqwest](https://github.com/seanmonstar/reqwest) for the async engine. TLS goes through rustls, trusting both its bundled roots and the system's — see [SECURITY.md](SECURITY.md).

See [SECURITY.md](SECURITY.md) for the threat model and security audit.

### Adding a language

In `src/i18n.rs`: add a variant to the `Lang` enum, include it in `Lang::ALL` and `label()`, and add the column to each `entry!`. The Settings selector picks it up automatically.

## Contributing

Issues and pull requests are welcome. If you're reporting a download failure, please include the full error message — hover over the status pill in the Errors tab to copy it.

## Support

Todo Downloader is free, open source, ad-free and telemetry-free (once a day it asks GitHub for the latest version number, and you can turn that off), and it will stay that way — **no feature is behind a paywall**. If it saves you time, there's a *Support this project* panel in **Settings** with links to Ko-fi, PayPal and GitHub Sponsors.

Those buttons simply open your browser. The application contains no payment SDK, no API keys and no credentials, and never sees payments or banking details.

## Legal notice

This is a tool for personal use: downloading content you already have legitimate access to, backing up your own posts, or archiving material with permission.

Respect each platform's terms of service and creators' copyright. **Responsibility for how it's used lies with the user.**

## License

[GPL-3.0-or-later](LICENSE) © 2026 Eric V. Gramunt

> **Todo Downloader v1.5.0 and later are licensed under GPL-3.0.**
> Versions up to and including v1.4.0 were released under the MIT License and remain available under those terms — see [LICENSE-HISTORY.md](LICENSE-HISTORY.md) for the full picture, including third-party components.

If you distribute this program or a modified version of it, GPL-3.0 requires you to pass on the same freedoms: the recipients must get the source code and the same rights you had.
