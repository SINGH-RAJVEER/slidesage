# Public pages

- Guides, the template gallery, About, Contact, and the privacy policy are static HTML, not React routes. Their text is in the first response, so search engines and AdSense reviewers read it without running the app or signing in.
- Every page shares one header, footer, and stylesheet (`apps/web/public/site.css`). They load no JavaScript. Pages that show slides also use `apps/web/content/slides.css`, served at `/slides.css`.
- The landing page and the sign-in and sign-up pages link to them through `SiteFooter`. Because the pages sit outside the router, the links are plain anchors that load a new document.

## Pages

| Path | Source |
| --- | --- |
| `/guides` | `guides.html`, with the guide list generated from `GUIDES` |
| `/guides/structure-a-presentation` | `guide-structure.html` |
| `/guides/write-slide-titles` | `guide-titles.html` |
| `/guides/how-many-slides` | `guide-slide-count.html` |
| `/guides/cite-sources` | `guide-sources.html` |
| `/guides/prompting-slidesage` | `guide-prompting.html` |
| `/templates` | `templates.html`, with the deck list generated from `TEMPLATE_PAGES` |
| `/templates/<name>` | `template-<name>.html`, one per starter deck |
| `/about` | `about.html` |
| `/contact` | `contact.html` |
| `/privacy` | `privacy.html` |

- Sources live in `apps/web/content/pages`. Each is a body fragment. The title, meta description, canonical URL, and read time come from `PAGES` in `apps/web/content/pages.ts`, along with the `updated` date shown on the page and used as `lastmod` in the sitemap. Change that date only when the page's text changes.
- Each guide and template page ends with a link to the next one in its list.
- Page bodies can use these tokens: `{{guides}}`, `{{templates}}`, `{{slide <template id> <position>}}` for a starter deck slide, and `{{example <name>}}` for a slide defined in `EXAMPLES`. `apps/web/content/slides.ts` draws them as static HTML that follows `CardView`'s layouts and theme colors. It covers only the layouts the starter decks use, with no charts or text fitting.
- Product facts in the copy (slide count 5 to 40, detail and tone options, point costs, research limits, the template takeaways, and the privacy policy's service list) are written by hand. Update the pages when those change.

## Home page

- `apps/web/content/home.ts` holds the landing page copy. The build writes it into `home.html`, a copy of the built `index.html`, and `LandingPage` renders the same string below the hero.
- `apps/web/public/_redirects` serves `home.html` at `/` with a 200 rewrite. Every other app route still gets `index.html`.
- `index.html` carries `noindex`, because Pages also returns it with a 200 for unknown URLs. `renderHomeDocument` removes the mark from `home.html`. If the rewrite is ever removed, remove the mark too, or `/` drops out of search.

## Build and dev server

- `contentPages` in `apps/web/content/plugin.ts` emits `<path>.html` for each page, plus `sitemap.xml` and `robots.txt`. Cloudflare Pages serves `about.html` at `/about` with no redirect. A folder index such as `about/index.html` would 308-redirect `/about` to `/about/`, away from the canonical URL, so keep the flat files. `guides.html` and the `guides/` folder sit side by side.
- The Vite dev server answers the same paths from the same renderer, so `/about` works locally before any build.
- Do not add a `404.html` to the build. Pages would stop falling back to `index.html`, and every client route would return 404.
- `robots.txt` allows all crawlers and points at the sitemap. The sitemap lists `/` and every page in `PAGES`.

## Adding a page

1. Write the body in `apps/web/content/pages/<name>.html`. Use `h2` and `h3`; the layout adds the `h1`.
2. Add an entry to `PAGES` (`GUIDES` for a guide, `TEMPLATE_PAGES` for a starter deck) with its path, file name, title, description, and `updated` date.
3. To link it from every page, add it to `SITE_LINKS` in `apps/web/content/links.ts`.

`apps/web/src/test/content/site.test.ts` fails when a page links to a path that is neither a public page, a known app route, nor a file in `public`, when the sitemap misses a page, and when a starter deck has no page.
