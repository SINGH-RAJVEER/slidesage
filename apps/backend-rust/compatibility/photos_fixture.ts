// Local provider fixture. Production clients still enforce provider-host limits.
export function startPhotoFixture() {
	const server = Bun.serve({
		hostname: "127.0.0.1",
		port: 0,
		fetch(request, server) {
			if (request.headers.get("authorization") !== "Client-ID rust-photo-fixture" || request.headers.get("accept-version") !== "v1")
				return new Response("provider authorization missing", { status: 401 });
			const url = new URL(request.url);
			const photo = (id: string) => ({
				id,
				width: 4800,
				height: 3200,
				alt_description: id === "fallback" ? "" : "  A <bright> office & people  ",
				description: id === "fallback" ? "" : "Fallback description",
				urls: { raw: "https://images.unsplash.com/photo-fixture?ixid=one&ixid=two", small: "https://images.unsplash.com/photo-fixture?w=300" },
				links: { html: "https://unsplash.com/photos/fixture?existing=1", download_location: `${server.url.origin}/track/${id}` },
				user: { name: "Photographer é", links: { html: "https://unsplash.com/@photographer" } },
			});
			if (url.pathname === "/search/photos") {
				const query = url.searchParams.get("query");
				if (url.searchParams.get("per_page") !== "24" || url.searchParams.get("content_filter") !== "high" || url.searchParams.get("orientation") !== "landscape")
					return new Response("bad search parameters", { status: 400 });
				if (query === "quota") return new Response("quota", { status: 429 });
				if (query === "missing") return new Response("missing", { status: 404 });
				if (query === "bad-json") return new Response("{bad JSON");
				if (query === "empty") return Response.json({ results: [] });
				return Response.json({ results: [photo("office"), photo("fallback")] });
			}
			if (url.pathname.startsWith("/photos/")) {
				const id = url.pathname.slice("/photos/".length);
				if (id === "missing") return new Response("missing", { status: 404 });
				if (id === "quota") return new Response("quota", { status: 429 });
				if (id === "bad-json") return new Response("not JSON");
				if (id === "wrong-id") return Response.json(photo("different"));
				if (id === "bad-hotlink") return Response.json({ ...photo(id), urls: { raw: "https://example.invalid/photo", small: "" } });
				if (id === "no-track") return Response.json({ ...photo(id), links: { html: "", download_location: "" } });
				if (id === "bad-track") return Response.json({ ...photo(id), links: { html: "", download_location: "http://example.invalid/track" } });
				return Response.json(photo(id));
			}
			if (url.pathname === "/track/track-fails") return new Response("quota", { status: 429 });
			if (url.pathname.startsWith("/track/")) return Response.json({ url: "https://images.unsplash.com/photo-fixture" });
			return new Response("missing", { status: 404 });
		},
	});
	return server;
}
