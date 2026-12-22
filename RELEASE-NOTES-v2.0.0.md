# Todo Downloader v2.0.0 (in progress)

Not released. Changes land here as they are finished.

## E-Hentai galleries in the Profile grid

Paste a gallery (`e-hentai.org/g/<id>/<token>/`) into **Profile**: every page of
it is read into one grid, with thumbnails, original file names, resolution and
size. Tick the photos you want and queue them. No torrent involved.

- **Paste a single photo** (`e-hentai.org/s/…`) and its gallery opens with that
  photo ticked. Pasted into Downloads, just that photo is fetched.
- **Originals need your account.** The site shows a reduced copy, 1280 px wide
  at most, and puts the original behind *Download original*, which redirects
  visitors to the sign-in page (measured: 1280×854 and 67 KB shown, 7952×5304
  and 12.24 MB original). With your e-hentai.org session (browser cookies or a
  `cookies.txt`) the app downloads the original; without it, the copy the site
  shows, saved with its width in the name (`008_photo_1280px.webp`) so it cannot
  pass for the original. Photos that are already small have no such split.
  Some photos measure the same in both versions and only differ in compression
  (938×1250: 114.6 KB shown, 621 KB original), so notices give the size too.
  Checked with a real account on Windows.
- What is queued is the photo's page, which does not expire; the image link,
  which does, is resolved when its turn comes. If the volunteer server behind it
  does not answer, another one is asked for.
- **One page per second**, across the whole application: the site blocks
  addresses for excessive page loads. Resolution is only asked for the photos in
  view. A used-up image quota, a temporary block and a content warning are each
  told apart and explained.
- Galleries the site tags as sexualising minors are neither listed nor
  downloaded.

ExHentai is not covered.
