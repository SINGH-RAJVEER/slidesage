/*
 * Draws cards as plain HTML for the public pages and the landing page copy.
 * The markup follows CardView's layouts and theme tokens, without its editor,
 * text fitting, or Tailwind classes. Styles are in `slides.css`.
 *
 * The cards import is a relative path so Vite bundles it into its config;
 * Node cannot load the package's extensionless imports by itself.
 */
import {
	type Card,
	CARD_TEMPLATES,
	CARD_THEME_DEFINITIONS,
	type ContentNode,
	convertCards,
	type RichText,
	type SampleAsset,
	type ThemeId,
} from "../../../libs/cards/src/index.ts";

export const escapeHtml = (value: string) =>
	value
		.replaceAll("&", "&amp;")
		.replaceAll("<", "&lt;")
		.replaceAll(">", "&gt;")
		.replaceAll('"', "&quot;");

function richText(value: RichText): string {
	return value
		.map((run) => {
			let html = escapeHtml(run.text);
			if (run.italic) html = `<em>${html}</em>`;
			if (run.bold) html = `<strong>${html}</strong>`;
			return html;
		})
		.join("");
}

const list = (items: { text: RichText }[]) =>
	`<ul>${items.map((item) => `<li>${richText(item.text)}</li>`).join("")}</ul>`;

function nodeHtml(node: ContentNode): string {
	switch (node.type) {
		case "heading":
			return `<p class="slide-heading">${richText(node.text)}</p>`;
		case "paragraph":
			return `<p>${richText(node.text)}</p>`;
		case "bullets":
			return list(node.items);
		case "quote":
			return `<blockquote>“${richText(node.text)}”</blockquote>${
				node.attribution ? `<p class="slide-muted">${escapeHtml(node.attribution)}</p>` : ""
			}`;
		case "steps":
			return `<ol>${node.items
				.map(
					(step, index) =>
						`<li><span class="slide-number">${String(index + 1).padStart(2, "0")}</span><strong>${escapeHtml(step.title)}</strong>${step.detail ? `<span>${richText(step.detail)}</span>` : ""}</li>`,
				)
				.join("")}</ol>`;
		case "columns":
			return `<div class="slide-columns">${node.columns
				.map(
					(column) =>
						`<div><strong>${escapeHtml(column.heading)}</strong>${list(column.items)}</div>`,
				)
				.join("")}</div>`;
		default:
			/* images and stats are placed by the layout; widgets are not used here */
			return "";
	}
}

function photoCredit(asset: SampleAsset | undefined): string {
	if (!asset) return "";
	const { photographer, photographerUrl } = asset.source;
	return `Photo by <a href="${escapeHtml(photographerUrl)}">${escapeHtml(photographer)}</a> on <a href="https://unsplash.com/?utm_source=slidesage&amp;utm_medium=referral">Unsplash</a>`;
}

export interface SlideOptions {
	card: Card;
	theme: ThemeId;
	position: number;
	assets?: Record<string, SampleAsset>;
	/** Shown under the slide. */
	caption?: string;
	/** Small print at the slide's bottom edge, where a deck puts its citations. */
	note?: string;
}

export function renderSlide({
	card,
	theme,
	position,
	assets,
	caption,
	note,
}: SlideOptions): string {
	const { palette, fonts } = CARD_THEME_DEFINITIONS[theme];
	const style = [
		...Object.entries(palette).map(([name, color]) => `--slide-${name}:${color}`),
		`--slide-heading-font:${fonts.heading.cssFamily}`,
		`--slide-body-font:${fonts.body.cssFamily}`,
	].join(";");
	const image = card.nodes.find((node) => node.type === "image");
	const asset = image ? assets?.[image.assetId] : undefined;
	const photo =
		image && asset
			? `<img src="${escapeHtml(asset.url.replace("w=1600&h=1000", "w=960&h=600"))}" alt="${escapeHtml(image.alt)}" width="960" height="600" loading="lazy" decoding="async" />`
			: "";
	const stats = card.nodes.filter((node) => node.type === "stat");
	const statRow = stats.length
		? `<div class="slide-columns slide-stats">${stats
				.map(
					(stat) =>
						`<div><strong>${escapeHtml(stat.value)}</strong><span>${escapeHtml(stat.label)}</span></div>`,
				)
				.join("")}</div>`
		: "";
	const heading = card.nodes.filter((node) => node.type === "heading").map(nodeHtml);
	const body = card.nodes.filter((node) => node.type !== "heading").map(nodeHtml);
	const footer = [note ? escapeHtml(note) : "", photoCredit(asset)].filter(Boolean).join(" · ");

	return `<figure class="slide">
	<div class="slide-face slide-${card.layout}" style="${escapeHtml(style)}">
		${photo}
		<div class="slide-content">
			<div class="slide-body">${heading.join("")}${statRow}${body.join("")}</div>
			<div class="slide-footer"><span>${footer}</span><span>${position}</span></div>
		</div>
	</div>${caption ? `\n\t<figcaption>${escapeHtml(caption)}</figcaption>` : ""}
</figure>`;
}

/** One slide of a starter deck, captioned with its takeaway unless told otherwise. */
export function renderTemplateSlide(templateId: string, position: number, caption?: string) {
	const template = CARD_TEMPLATES.find((candidate) => candidate.id === templateId);
	const card = template?.document.cards[template.document.cardOrder[position - 1] ?? ""];
	if (!template || !card) throw new Error(`No slide ${position} in template ${templateId}`);
	return renderSlide({
		card,
		theme: template.theme,
		position,
		assets: template.assets,
		caption: caption ?? card.takeaway,
	});
}

interface ExampleSlide {
	theme: ThemeId;
	layout: string;
	nodes: unknown[];
	caption: string;
	note?: string;
}

/** Slides written for the guides, mostly the "before" half of a comparison. */
const EXAMPLES: Record<string, ExampleSlide> = {
	"label-title": {
		theme: "cobalt",
		layout: "bullets",
		nodes: [
			{ type: "heading", text: "Rollout" },
			{
				type: "bullets",
				items: [
					"One team will be invited to take part in the initial pilot phase.",
					"Usage and friction will be tracked, reviewed and shared.",
					"Further teams will be added following a review of the pilot.",
				],
			},
		],
		caption: "Before: a label title, with the point left for the audience to find",
	},
	"claim-title": {
		theme: "cobalt",
		layout: "process",
		nodes: [
			{ type: "heading", text: "Expand only after the pilot meets its goals" },
			{
				type: "steps",
				items: [
					{ title: "Invite", detail: "Start with one team and a baseline." },
					{ title: "Learn", detail: "Track friction and review usage." },
					{ title: "Expand", detail: "Roll out after the pilot review." },
				],
			},
		],
		caption: "After: the title states the rule, and three short steps support it",
	},
	uncited: {
		theme: "mono",
		layout: "stats",
		nodes: [
			{ type: "heading", text: "Support requests fell after the redesign" },
			{ type: "stat", value: "31%", label: "Fewer requests" },
			{ type: "stat", value: "6 months", label: "Period measured" },
		],
		caption: "Before: nothing says where the figure came from (example data)",
	},
	cited: {
		theme: "mono",
		layout: "stats",
		nodes: [
			{ type: "heading", text: "Support requests fell after the redesign" },
			{ type: "stat", value: "31%", label: "Fewer requests than the six months before" },
			{ type: "stat", value: "6 months", label: "January to June, all customers" },
		],
		note: "Source: our support tickets, January to June",
		caption: "After: one line at the bottom edge names the data and the period (example data)",
	},
};

export function renderExampleSlide(name: string): string {
	const example = EXAMPLES[name];
	if (!example) throw new Error(`Unknown example slide: ${name}`);
	const [result] = convertCards({
		operationId: `example-${name}`,
		sourceIds: [],
		cards: [
			{
				position: 1,
				role: "evidence",
				takeaway: example.caption,
				draft: { layout: example.layout, nodes: example.nodes },
			},
		],
	});
	if (!result || "issue" in result) {
		throw new Error(`Example slide ${name}: ${result?.issue.message}`);
	}
	return renderSlide({
		card: result.card,
		theme: example.theme,
		position: 1,
		caption: example.caption,
		note: example.note,
	});
}
