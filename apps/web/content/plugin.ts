import type { Plugin } from "vite";
import { PAGES } from "./pages.ts";
import {
	readBody,
	readSlideStyles,
	renderHomeDocument,
	renderPage,
	renderRobots,
	renderSitemap,
} from "./site.ts";

/**
 * Publishes the information pages as plain HTML, so search engines and ad
 * reviewers read their text without running the app. Cloudflare Pages serves
 * `about.html` at `/about` (a folder index would redirect to `/about/`); the
 * dev server answers the same paths.
 *
 * It also emits `home.html`, the app shell with the landing page's text, which
 * `public/_redirects` serves at `/`.
 */
export function contentPages(root: string): Plugin {
	const byPath = new Map(PAGES.map((page) => [page.path, page]));

	return {
		name: "slidesage-content-pages",
		configureServer(server) {
			server.middlewares.use((req, res, next) => {
				const path = (req.url ?? "").split("?")[0]?.replace(/\/$/, "") ?? "";
				const page = byPath.get(path);
				if (page) {
					res.setHeader("Content-Type", "text/html; charset=utf-8");
					res.end(renderPage(page, readBody(root, page)));
					return;
				}
				if (path === "/slides.css") {
					res.setHeader("Content-Type", "text/css; charset=utf-8");
					res.end(readSlideStyles(root));
					return;
				}
				if (path === "/sitemap.xml" || path === "/robots.txt") {
					res.setHeader(
						"Content-Type",
						path === "/robots.txt" ? "text/plain; charset=utf-8" : "application/xml",
					);
					res.end(path === "/robots.txt" ? renderRobots() : renderSitemap());
					return;
				}
				next();
			});
		},
		generateBundle: {
			/* after Vite has added the built index.html to the bundle */
			order: "post",
			handler(_, bundle) {
				const shell = bundle["index.html"];
				if (shell?.type !== "asset") throw new Error("The build has no index.html");
				this.emitFile({
					type: "asset",
					fileName: "home.html",
					source: renderHomeDocument(String(shell.source)),
				});
				for (const page of PAGES) {
					this.emitFile({
						type: "asset",
						fileName: `${page.path.slice(1)}.html`,
						source: renderPage(page, readBody(root, page)),
					});
				}
				this.emitFile({
					type: "asset",
					fileName: "slides.css",
					source: readSlideStyles(root),
				});
				this.emitFile({ type: "asset", fileName: "sitemap.xml", source: renderSitemap() });
				this.emitFile({ type: "asset", fileName: "robots.txt", source: renderRobots() });
			},
		},
	};
}
