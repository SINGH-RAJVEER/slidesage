import { Button } from "@slidesage/ui/components/button";
import { Link } from "react-router-dom";

export default function NotFoundPage() {
	return (
		<main className="flex min-h-screen flex-col items-center justify-center px-6 text-center">
			<p className="text-sm font-medium tracking-[0.2em] text-white/40">404</p>
			<h1 className="mt-4 font-serif text-4xl text-[#f3ead5] sm:text-5xl">Page not found</h1>
			<p className="mt-4 max-w-md text-white/60">
				The page you're looking for doesn't exist or was moved.
			</p>
			<div className="mt-8 flex flex-wrap items-center justify-center gap-3">
				<Button asChild variant="secondary">
					<Link to="/">Back to SlideSage</Link>
				</Button>
				<Button asChild variant="ghost" className="text-white/60 hover:text-white">
					<a href="/guides">Read the guides</a>
				</Button>
			</div>
		</main>
	);
}
