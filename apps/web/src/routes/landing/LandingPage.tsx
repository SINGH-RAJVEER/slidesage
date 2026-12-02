import { SiteFooter } from "../../app/SiteFooter";
import { SlideRingHero } from "./SlideRingHero";

export default function LandingPage() {
	return (
		<div className="w-full overflow-x-hidden bg-[hsl(222_27%_12%)]">
			{/* the hero fills the first screen; the footer waits below it */}
			<div className="h-dvh w-full touch-pan-y">
				<SlideRingHero />
			</div>
			<SiteFooter />
		</div>
	);
}
