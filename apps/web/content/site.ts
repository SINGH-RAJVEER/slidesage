import { readFileSync } from "node:fs";
import { join } from "node:path";
import { HOME_DESCRIPTION, HOME_TITLE, HOME_UPDATED, renderHome } from "./home.ts";
import { REPOSITORY_URL, SITE_LINKS } from "./links.ts";
import { type ContentPage, GUIDES, PAGES, SITE_ORIGIN, TEMPLATE_PAGES } from "./pages.ts";
import { escapeHtml, renderExampleSlide, renderTemplateSlide } from "./slides.ts";

const pagesDir = (root: string) => join(root, "content", "pages");

/** The slide and landing copy styles, which the app also bundles with its landing page. */
export const readSlideStyles = (root: string) =>
	readFileSync(join(root, "content", "slides.css"), "utf8");

/**
 * Reads a page body and expands its tokens: `{{guides}}` and `{{templates}}`
 * to those lists, `{{slide <template id> <position>}}` to a starter deck's
 * slide, and `{{example <name>}}` to a slide written for a guide.
 */
export function readBody(root: string, page: ContentPage): string {
	const body = readFileSync(join(pagesDir(root), `${page.file}.html`), "utf8");
	return body
		.replace("{{guides}}", guideList)
		.replace("{{templates}}", templateList)
		.replace(/\{\{slide ([\w-]+) (\d+)\}\}/g, (_, id: string, position: string) =>
			renderTemplateSlide(id, Number(position)),
		)
		.replace(/\{\{example ([\w-]+)\}\}/g, (_, name: string) => renderExampleSlide(name));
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

function templateList(): string {
	const items = TEMPLATE_PAGES.map(
		(page) => `\t<li>
		${renderTemplateSlide(page.deck?.templateId ?? "", 1, page.deck?.audience)}
		<a href="${page.path}">${escapeHtml(page.title)}</a>
		<p>${escapeHtml(page.description)}</p>
	</li>`,
	).join("\n");
	return `<ul class="guide-list">\n${items}\n</ul>`;
}

/** Links a guide or template page to the one after it. */
function nextPage(page: ContentPage): string {
	const series = page.guide ? GUIDES : TEMPLATE_PAGES;
	const index = series.findIndex((candidate) => candidate.path === page.path);
	if (index === -1) return "";
	const next = series[(index + 1) % series.length];
	if (!next || next === page) return "";
	return `<aside class="next">
	<span class="meta">Next ${page.guide ? "guide" : "template"}</span>
	<a href="${next.path}">${escapeHtml(next.title)}</a>
</aside>`;
}

const formatDate = (iso: string) =>
	new Date(iso).toLocaleDateString("en-GB", {
		day: "numeric",
		month: "long",
		year: "numeric",
		timeZone: "UTC",
	});

function siteFooter(): string {
	const links = SITE_LINKS.map((link) => `<a href="${link.href}">${link.label}</a>`).join("");
	return `<footer class="site-footer">
			<nav aria-label="Footer">${links}<a href="${REPOSITORY_URL}">GitHub</a></nav>
			<p>SlideSage, a presentation builder with cited web research.</p>
		</footer>`;
}

/** Web fonts for the page text and for the starter decks' themes. */
const FONT_LINKS = `<link rel="preconnect" href="https://fonts.googleapis.com" />
		<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />
		<link href="https://fonts.googleapis.com/css2?family=DM+Sans:ital,wght@0,400;0,500;0,600;1,400&family=Fraunces:wght@500;600&family=IBM+Plex+Mono:wght@600&family=Space+Grotesk:wght@500;600&display=swap" rel="stylesheet" />`;

/** Wraps a page body in the shared public layout. */
export function renderPage(page: ContentPage, body: string): string {
	const title = page.title.includes("SlideSage") ? page.title : `${page.title} | SlideSage`;
	const nav = SITE_LINKS.slice(0, 3)
		.map(
			(link) =>
				`<a href="${link.href}"${page.path.startsWith(link.href) ? ' aria-current="page"' : ""}>${link.label}</a>`,
		)
		.join("");
	const facts = [
		page.guide ? `${page.guide.minutes} minute read` : "",
		`Updated <time datetime="${page.updated}">${formatDate(page.updated)}</time>`,
	].filter(Boolean);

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
		${FONT_LINKS}
		<link rel="stylesheet" href="/site.css" />
		<link rel="stylesheet" href="/slides.css" />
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
				<p class="meta">${facts.join(" · ")}</p>
${body.trim()}
				${nextPage(page)}
			</article>
		</main>
		${siteFooter()}
	</body>
</html>
`;
}

/**
 * Turns the built app shell into the page served at `/`. The shell itself is
 * marked noindex, because Cloudflare Pages answers every unknown URL with it;
 * this copy drops that mark and carries the landing page's text. React
 * replaces the text with the same page once it starts.
 */
export function renderHomeDocument(shell: string): string {
	const swap = (html: string, pattern: RegExp, value: string) => {
		if (!pattern.test(html)) throw new Error(`index.html no longer matches ${pattern}`);
		return html.replace(pattern, () => value);
	};
	let html = swap(
		shell,
		/<meta name="robots" content="noindex" \/>/,
		`<link rel="canonical" href="${SITE_ORIGIN}/" />
		<meta property="og:title" content="${escapeHtml(HOME_TITLE)}" />
		<meta property="og:description" content="${escapeHtml(HOME_DESCRIPTION)}" />
		<meta property="og:type" content="website" />
		<meta property="og:url" content="${SITE_ORIGIN}/" />
		<link rel="stylesheet" href="/slides.css" />`,
	);
	html = swap(html, /<title>[^<]*<\/title>/, `<title>${escapeHtml(HOME_TITLE)}</title>`);
	html = swap(
		html,
		/<meta\s+name="description"\s+content="[^"]*"\s*\/>/,
		`<meta name="description" content="${escapeHtml(HOME_DESCRIPTION)}" />`,
	);
	return swap(
		html,
		/(<div id="root"[^>]*>)<\/div>\s*<noscript>[\s\S]*?<\/noscript>/,
		`<div id="root" class="flex flex-col w-full min-h-screen">
			<div class="home-first-screen"></div>
			<main class="home-copy">${renderHome()}</main>
			${siteFooter()}
		</div>
		<noscript><style>.home-first-screen { display: none; }</style></noscript>`,
	);
}

/** Lists every public page, plus the landing page, for search engines. */
export function renderSitemap(): string {
	const urls = [{ path: "/", updated: HOME_UPDATED }, ...PAGES]
		.map(
			({ path, updated }) =>
				`\t<url><loc>${SITE_ORIGIN}${path}</loc><lastmod>${updated}</lastmod></url>`,
		)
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
