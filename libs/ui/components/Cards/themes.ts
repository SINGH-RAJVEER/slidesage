import { CARD_THEME_DEFINITIONS, type ThemeId } from "@slidesage/cards";
import type { CSSProperties } from "react";
/*
 * The theme fonts, self-hosted. Every themed render reads CARD_THEMES, so the
 * @font-face rules ship with the slide code instead of in the global
 * stylesheet, and a page that shows no slides never loads them. Each face
 * downloads only when text uses it, and only for the scripts on the page.
 * CardView refits once they arrive. The styles match THEME_FONTS: weights
 * 400-700, with italic 400 and 700 where the family has italics.
 */
import "@fontsource-variable/dm-sans/wght.css";
import "@fontsource-variable/dm-sans/wght-italic.css";
import "@fontsource-variable/fraunces/wght.css";
import "@fontsource-variable/fraunces/wght-italic.css";
import "@fontsource-variable/space-grotesk/wght.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/400-italic.css";
import "@fontsource/ibm-plex-mono/500.css";
import "@fontsource/ibm-plex-mono/600.css";
import "@fontsource/ibm-plex-mono/700.css";
import "@fontsource/ibm-plex-mono/700-italic.css";

/** Class names kept compatible with existing CardView consumers. */
export interface CardTheme {
	surface: string;
	heading: string;
	body: string;
	muted: string;
	accent: string;
	rule: string;
	style?: CSSProperties;
}

export const CARD_THEMES = Object.fromEntries(
	Object.values(CARD_THEME_DEFINITIONS).map((theme) => [
		theme.id,
		{
			surface: "bg-[var(--card-surface)] shadow-[0_24px_60px_rgba(0,0,0,0.25)]",
			heading: "text-[color:var(--card-heading)] font-[family-name:var(--card-heading-font)]",
			body: "text-[color:var(--card-body)]",
			muted: "text-[color:var(--card-muted)]",
			accent: "text-[color:var(--card-accent)]",
			rule: "border-[color:var(--card-rule)]",
			style: {
				...Object.fromEntries(
					Object.entries(theme.palette).map(([key, color]) => [`--card-${key}`, color]),
				),
				...Object.fromEntries(
					theme.chart.series.map((color, index) => [`--card-series-${index + 1}`, color]),
				),
				"--card-positive": theme.chart.positive,
				"--card-caution": theme.chart.caution,
				"--card-heading-font": theme.fonts.heading.cssFamily,
				fontFamily: theme.fonts.body.cssFamily,
			} as CSSProperties,
		},
	]),
) as Record<ThemeId, CardTheme>;
