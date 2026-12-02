import { readFileSync } from "node:fs";
import { join } from "node:path";
import { REPOSITORY_URL, SITE_LINKS } from "./links.ts";

/** The production origin, used for canonical links and the sitemap. */
export const SITE_ORIGIN = "https://slidesage.app";

export interface ContentPage {
	/** URL path without a trailing slash, served from `<path>.html`. */
	path: string;
	/** Fragment under `content/pages`, without the extension. */
	file: string;
	title: string;
	description: string;
	/** Guides are listed on `/guides` in this order. */
	guide?: { minutes: number };
}

export const GUIDES: ContentPage[] = [
	{
		path: "/guides/structure-a-presentation",
		file: "guide-structure",
		title: "How to structure a presentation",
		description:
			"A five-part structure for talks that need a decision at the end, with the questions each part has to answer.",
		guide: { minutes: 7 },
	},
	{
		path: "/guides/write-slide-titles",
		file: "guide-titles",
		title: "Write slide titles that make the point",
		description:
			"Replace topic labels with full-sentence titles so a reader can follow the argument from the titles alone.",
		guide: { minutes: 6 },
	},
	{
		path: "/guides/how-many-slides",
		file: "guide-slide-count",
		title: "How many slides does a talk need?",
		description:
			"Work out a slide count from the time you have and the job each slide does, instead of a minutes-per-slide rule.",
		guide: { minutes: 6 },
	},
	{
		path: "/guides/cite-sources",
		file: "guide-sources",
		title: "Cite sources on slides without clutter",
		description:
			"Where to put citations, how short they can be, and how SlideSage's web research keeps a record of every source.",
		guide: { minutes: 5 },
	},
	{
		path: "/guides/prompting-slidesage",
		file: "guide-prompting",
		title: "Get a better first draft from SlideSage",
		description:
			"What to put in a prompt, how the detail, tone and slide count settings change the draft, and when to edit the outline first.",
		guide: { minutes: 8 },
	},
];

export const PAGES: ContentPage[] = [
	{
		path: "/guides",
		file: "guides",
		title: "Presentation guides",
		description:
			"Practical guides on structuring talks, writing slide titles, choosing a slide count and citing sources.",
	},
	...GUIDES,
	{
		path: "/templates",
		file: "templates",
		title: "Presentation templates",
		description:
			"Six starter decks for proposals, lessons, case studies, workshops, launches and technical briefings, with what each slide is for.",
	},
	{
		path: "/about",
		file: "about",
		title: "About SlideSage",
		description:
			"What SlideSage does, how generation and research work, and how the service is paid for.",
	},
	{
		path: "/contact",
		file: "contact",
		title: "Contact",
		description: "How to reach the people who build SlideSage, report a bug or ask a question.",
	},
	{
		path: "/privacy",
		file: "privacy",
		title: "Privacy policy",
		description:
			"What SlideSage collects, why, which services process it, how advertising cookies work, and the choices you have.",
	},
];

const escapeHtml = (value: string) =>
	value
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replaceAll(">", "&gt;")
		.replaceAll('"', "&quot;");

const pagesDir = (root: string) => join(root, "content", "pages");

/** Reads a page body. `{{guides}}` expands to the guide list. */
export function readBody(root: string, page: ContentPage): string {
	const body = readFileSync(join(pagesDir(root), `${page.file}.html`), "utf8");
	return body.replace("{{guides}}", guideList());
}

function guideList(): string {
	const items = GUIDES.map(
		(guide) => `\t<li>
		<a href="${guide.path}">${escapeHtml(guide.title)}</a>
		<p>${escapeHtml(guide.description)}</p>
		<span class="meta">${guide.guide?.minutes ?? 5} minute read</span>
	</li>`,
	).join("\n");
	return `<ul class="guide-list">\n${items}\n</ul>`;
}

function nextGuide(page: ContentPage): string {
	const index = GUIDES.findIndex((guide) => guide.path === page.path);
	if (index === -1) return "";
	const next = GUIDES[(index + 1) % GUIDES.length];
	if (!next || next === page) return "";
	return `<aside class="next">
	<span class="meta">Next guide</span>
	<a href="${next.path}">${escapeHtml(next.title)}</a>
</aside>`;
}

/** Wraps a page body in the shared public layout. */
export function renderPage(page: ContentPage, body: string): string {
	const title = page.title.includes("SlideSage") ? page.title : `${page.title} | SlideSage`;
	const nav = SITE_LINKS.slice(0, 3)
		.map(
			(link) =>
				`<a href="${link.href}"${page.path.startsWith(link.href) ? ' aria-current="page"' : ""}>${link.label}</a>`,
		)
		.join("");
	const footer = SITE_LINKS.map((link) => `<a href="${link.href}">${link.label}</a>`).join("");
	const readTime = page.guide ? `<p class="meta">${page.guide.minutes} minute read</p>` : "";

	return `<!DOCTYPE html>
<html lang="en">
	<head>
		<meta charset="UTF-8" />
		<meta name="viewport" content="width=device-width, initial-scale=1.0" />
		<meta name="theme-color" content="#161b27" />
		<title>${escapeHtml(title)}</title>
		<meta name="description" content="${escapeHtml(page.description)}" />
		<link rel="canonical" href="${SITE_ORIGIN}${page.path}" />
		<meta property="og:title" content="${escapeHtml(page.title)}" />
		<meta property="og:description" content="${escapeHtml(page.description)}" />
		<meta property="og:type" content="${page.guide ? "article" : "website"}" />
		<meta property="og:url" content="${SITE_ORIGIN}${page.path}" />
		<link rel="icon" href="/favicon.svg" type="image/svg+xml" />
		<link rel="preconnect" href="https://fonts.googleapis.com" />
		<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />
		<link href="https://fonts.googleapis.com/css2?family=DM+Sans:ital,wght@0,400;0,500;0,600;1,400&family=Fraunces:wght@500;600&display=swap" rel="stylesheet" />
		<link rel="stylesheet" href="/site.css" />
	</head>
	<body>
		<header class="site-header">
			<a class="wordmark" href="/landing"><img src="/wordmark.svg" alt="SlideSage" width="118" height="36" /></a>
			<nav aria-label="Site">${nav}</nav>
			<a class="cta" href="/">Open SlideSage</a>
		</header>
		<main>
			<article>
				<h1>${escapeHtml(page.title)}</h1>
				${readTime}
${body.trim()}
				${nextGuide(page)}
			</article>
		</main>
		<footer class="site-footer">
			<nav aria-label="Footer">${footer}<a href="${REPOSITORY_URL}">GitHub</a></nav>
			<p>SlideSage, a presentation builder with cited web research.</p>
		</footer>
	</body>
</html>
`;
}

/** Lists every public page, plus the landing page, for search engines. */
export function renderSitemap(): string {
	const urls = ["/", ...PAGES.map((page) => page.path)]
		.map((path) => `\t<url><loc>${SITE_ORIGIN}${path}</loc></url>`)
		.join("\n");
	return `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${urls}
</urlset>
`;
}

export function renderRobots(): string {
	return `User-agent: *
Allow: /

Sitemap: ${SITE_ORIGIN}/sitemap.xml
`;
}
