/** What the public pages are. Kept free of Node imports so the app can use it. */

/** The production origin, used for canonical links and the sitemap. */
export const SITE_ORIGIN = "https://slidesage.app";

export interface ContentPage {
	/** URL path without a trailing slash, served from `<path>.html`. */
	path: string;
	/** Fragment under `content/pages`, without the extension. */
	file: string;
	title: string;
	description: string;
	/** ISO date of the last change to the page's text, shown on it and in the sitemap. */
	updated: string;
	/** Guides are listed on `/guides` in this order. */
	guide?: { minutes: number };
	/** The starter deck a template page shows, listed on `/templates` in this order. */
	deck?: { templateId: string; audience: string };
}

export const GUIDES: ContentPage[] = [
	{
		path: "/guides/structure-a-presentation",
		file: "guide-structure",
		title: "How to structure a presentation",
		description:
			"A five-part structure for talks that need a decision at the end, with the questions each part has to answer.",
		updated: "2026-12-23",
		guide: { minutes: 5 },
	},
	{
		path: "/guides/write-slide-titles",
		file: "guide-titles",
		title: "Write slide titles that make the point",
		description:
			"Replace topic labels with full-sentence titles so a reader can follow the argument from the titles alone.",
		updated: "2026-12-23",
		guide: { minutes: 4 },
	},
	{
		path: "/guides/how-many-slides",
		file: "guide-slide-count",
		title: "How many slides does a talk need?",
		description:
			"Work out a slide count from the time you have and the job each slide does, instead of a minutes-per-slide rule.",
		updated: "2026-12-23",
		guide: { minutes: 4 },
	},
	{
		path: "/guides/cite-sources",
		file: "guide-sources",
		title: "Cite sources on slides without clutter",
		description:
			"Where to put citations, how short they can be, and how SlideSage's web research keeps a record of every source.",
		updated: "2026-12-23",
		guide: { minutes: 4 },
	},
	{
		path: "/guides/prompting-slidesage",
		file: "guide-prompting",
		title: "Get a better first draft from SlideSage",
		description:
			"What to put in a prompt, how the detail, tone and slide count settings change the draft, and when to edit the outline first.",
		updated: "2026-12-23",
		guide: { minutes: 5 },
	},
];

export const TEMPLATE_PAGES: ContentPage[] = [
	{
		path: "/templates/business-proposal",
		file: "template-business-proposal",
		title: "Business proposal template",
		description:
			"A five-slide proposal that asks for a trial instead of a commitment, with notes on what each slide does and what to change.",
		updated: "2026-12-23",
		deck: { templateId: "ocean-proposal", audience: "Asking for money, space or permission" },
	},
	{
		path: "/templates/lesson-plan",
		file: "template-lesson-plan",
		title: "Lesson plan template",
		description:
			"A short lesson built on questions and a field activity, shown slide by slide, with ways to adapt it to other subjects.",
		updated: "2026-12-23",
		deck: { templateId: "grove-lesson", audience: "Teaching one idea in one class" },
	},
	{
		path: "/templates/design-case-study",
		file: "template-design-case-study",
		title: "Design case study template",
		description:
			"A portfolio case study told as brief, change, process and result, with notes on presenting a project to clients.",
		updated: "2026-12-23",
		deck: {
			templateId: "orchid-portfolio",
			audience: "Showing a client or employer your work",
		},
	},
	{
		path: "/templates/team-workshop",
		file: "template-team-workshop",
		title: "Team workshop template",
		description:
			"A facilitation deck that ends with a decision and an owner, with a one-hour running order and notes for each slide.",
		updated: "2026-12-23",
		deck: { templateId: "sand-workshop", audience: "Running a session that needs a decision" },
	},
	{
		path: "/templates/product-launch",
		file: "template-product-launch",
		title: "Product launch template",
		description:
			"An internal launch pitch built around a pilot and public targets, with notes on each slide and what to replace.",
		updated: "2026-12-23",
		deck: { templateId: "cobalt-launch", audience: "Getting a team to try a release first" },
	},
	{
		path: "/templates/technical-briefing",
		file: "template-technical-briefing",
		title: "Technical briefing template",
		description:
			"A design review deck about safe job retries that asks engineers to test a real failure, explained slide by slide.",
		updated: "2026-12-23",
		deck: { templateId: "mono-briefing", audience: "Agreeing an approach with engineers" },
	},
];

export const PAGES: ContentPage[] = [
	{
		path: "/guides",
		file: "guides",
		title: "Presentation guides",
		description:
			"Practical guides on structuring talks, writing slide titles, choosing a slide count and citing sources.",
		updated: "2026-12-23",
	},
	...GUIDES,
	{
		path: "/templates",
		file: "templates",
		title: "Presentation templates",
		description:
			"Six starter decks for proposals, lessons, case studies, workshops, launches and technical briefings, with every slide shown and explained.",
		updated: "2026-12-23",
	},
	...TEMPLATE_PAGES,
	{
		path: "/about",
		file: "about",
		title: "About SlideSage",
		description:
			"What SlideSage does, how generation and research work, and how the service is paid for.",
		updated: "2026-12-02",
	},
	{
		path: "/contact",
		file: "contact",
		title: "Contact",
		description: "How to reach the people who build SlideSage, report a bug or ask a question.",
		updated: "2026-12-02",
	},
	{
		path: "/privacy",
		file: "privacy",
		title: "Privacy policy",
		description:
			"What SlideSage collects, why, which services process it, how advertising cookies work, and the choices you have.",
		updated: "2026-12-23",
	},
];
