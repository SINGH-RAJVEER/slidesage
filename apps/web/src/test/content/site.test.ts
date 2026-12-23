import { describe, expect, it } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { CARD_TEMPLATES } from "@slidesage/cards";
import { renderHome } from "../../../content/home";
import { SITE_LINKS } from "../../../content/links";
import { PAGES, TEMPLATE_PAGES } from "../../../content/pages";
import { readBody, renderHomeDocument, renderPage, renderSitemap } from "../../../content/site";
import { ROUTES } from "../../app/router/paths";

const webRoot = join(import.meta.dir, "../../..");
const pagePaths = new Set(PAGES.map((page) => page.path));
/* app routes the public pages may link to */
const appPaths = new Set<string>([
	ROUTES.home,
	ROUTES.landing,
	ROUTES.signUp,
	ROUTES.feedback,
	ROUTES.purchase,
]);

describe("public content pages", () => {
	it("links only to pages and app routes that exist", () => {
		const documents = PAGES.map((page) => ({
			path: page.path,
			html: renderPage(page, readBody(webRoot, page)),
		}));
		for (const { path, html } of [...documents, { path: "/", html: renderHome() }]) {
			const hrefs = [...html.matchAll(/href="(\/[^"]*)"/g)].map((match) => match[1] ?? "");
			for (const href of hrefs) {
				const known =
					pagePaths.has(href) ||
					appPaths.has(href) ||
					href === "/slides.css" ||
					existsSync(join(webRoot, "public", href));
				expect(known, `${path} links to ${href}`).toBe(true);
			}
		}
	});

	it("puts every page's text in the HTML, under its own title and description", () => {
		for (const page of PAGES) {
			const html = renderPage(page, readBody(webRoot, page));
			expect(html).toContain(`<h1>${page.title.replaceAll("&", "&amp;")}</h1>`);
			expect(html).toContain(`<meta name="description" content="`);
			expect(html).not.toContain("{{");
		}
	});

	it("shows all five slides of every starter deck on its own page", () => {
		expect(TEMPLATE_PAGES.map((page) => page.deck?.templateId)).toEqual(
			CARD_TEMPLATES.map((template) => template.id),
		);
		for (const page of TEMPLATE_PAGES) {
			const html = renderPage(page, readBody(webRoot, page));
			const template = CARD_TEMPLATES.find((deck) => deck.id === page.deck?.templateId);
			for (const card of Object.values(template?.document.cards ?? {})) {
				expect(html).toContain(`<figcaption>${card.takeaway}</figcaption>`);
			}
		}
	});

	it("serves the landing copy at / and keeps the app shell out of search", () => {
		const shell = readFileSync(join(webRoot, "index.html"), "utf8");
		const home = renderHomeDocument(shell);

		expect(shell).toContain('content="noindex"');
		expect(home).not.toContain("noindex");
		expect(home).toContain('<link rel="canonical" href="https://slidesage.app/" />');
		expect(home).toContain(renderHome());
		expect(home).toContain('src="/src/app/main.tsx"');
	});

	it("lists every page and footer link in the sitemap", () => {
		const sitemap = renderSitemap();
		for (const path of [...pagePaths, ...SITE_LINKS.map((link) => link.href)]) {
			expect(sitemap).toContain(`<loc>https://slidesage.app${path}</loc>`);
		}
	});
});
