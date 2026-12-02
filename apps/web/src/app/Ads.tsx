import { AdSlot } from "@slidesage/ui/components/AdSlot";
import { useIsMobile } from "@slidesage/ui/hooks/useIsMobile";
import type { AdPlacement } from "@slidesage/ui/lib/ads";
import { PrefetchLink } from "./PrefetchLink";
import { ROUTES } from "./router/paths";

interface InlineAdProps {
	placement: AdPlacement;
	maxWidth: number;
	className?: string;
}

/** A 90 pixel tall ad in the page's flow, on the desktop layout only. */
export function InlineAd({ placement, maxWidth, className }: InlineAdProps) {
	if (useIsMobile()) return null;
	return (
		<AdSlot
			placement={placement}
			height={90}
			maxWidth={maxWidth}
			purchaseHref={ROUTES.purchase}
			LinkComponent={PrefetchLink}
			className={className}
		/>
	);
}
