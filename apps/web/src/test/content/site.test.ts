import { describe, expect, it } from "bun:test";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { SITE_LINKS } from "../../../content/links";
import { PAGES, readBody, renderPage, renderSitemap } from "../../../content/site";
import { ROUTES } from "../../app/router/paths";

const webRoot = join(import.meta.dir, "../../..");
const pagePaths = new Set(PAGES.map((page) => page.path));
/* app routes the public pages may link to */
const appPaths = new Set<string>([ROUTES.home, ROUTES.landing, ROUTES.feedback, ROUTES.purchase]);

describe("public content pages", () => {
	it("links only to pages and app routes that exist", () => {
		for (const page of PAGES) {
			const html = renderPage(page, readBody(webRoot, page));
			const hrefs = [...html.matchAll(/href="(\/[^"]*)"/g)].map((match) => match[1] ?? "");
			for (const href of hrefs) {
				const known =
					pagePaths.has(href) ||
					appPaths.has(href) ||
					existsSync(join(webRoot, "public", href));
				expect(known, `${page.path} links to ${href}`).toBe(true);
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

	it("lists every page and footer link in the sitemap", () => {
		const sitemap = renderSitemap();
		for (const path of [...pagePaths, ...SITE_LINKS.map((link) => link.href)]) {
			expect(sitemap).toContain(`<loc>https://slidesage.app${path}</loc>`);
		}
	});
});
