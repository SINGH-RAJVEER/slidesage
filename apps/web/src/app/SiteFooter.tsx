import { cn } from "@slidesage/ui/lib/utils";
import { REPOSITORY_URL, SITE_LINKS } from "../../content/links";

/**
 * Links to the public information pages, matching the footer those pages
 * carry (`public/site.css`). They are static HTML outside the app's router,
 * so these are plain anchors that load a new page.
 */
export function SiteFooter({ className }: { className?: string }) {
	return (
		<footer className={cn("border-t border-white/10 px-4 pt-8 pb-12 text-sm", className)}>
			<div className="mx-auto max-w-6xl">
				<nav aria-label="Site" className="flex flex-wrap gap-x-6 gap-y-2">
					{SITE_LINKS.map((link) => (
						<a
							key={link.href}
							href={link.href}
							className="text-white/50 transition-colors hover:text-white"
						>
							{link.label}
						</a>
					))}
					<a
						href={REPOSITORY_URL}
						className="text-white/50 transition-colors hover:text-white"
					>
						GitHub
					</a>
				</nav>
				<p className="mt-3 text-white/40">
					SlideSage, a presentation builder with cited web research.
				</p>
			</div>
		</footer>
	);
}
