import { renderHome } from "../../../content/home";
import { SiteFooter } from "../../app/SiteFooter";
import { SlideRingHero } from "./SlideRingHero";
import "../../../content/slides.css";

const HOME_COPY = { __html: renderHome() };

export default function LandingPage() {
	return (
		<div className="w-full overflow-x-hidden bg-[hsl(222_27%_12%)]">
			{/* the hero fills the first screen; the copy and footer wait below it */}
			<div className="h-dvh w-full touch-pan-y">
				<SlideRingHero />
			</div>
			{/* our own static markup, the same string the build writes into the page */}
			<main className="home-copy" dangerouslySetInnerHTML={HOME_COPY} />
			<SiteFooter />
		</div>
	);
}
