/*
 * The landing page's copy, below its hero. The build writes it into the HTML
 * served at `/` and LandingPage renders the same string, so a reader gets the
 * same page with or without JavaScript. Styles are in `slides.css`.
 */
import { GUIDES, TEMPLATE_PAGES } from "./pages.ts";
import { escapeHtml, renderTemplateSlide } from "./slides.ts";

export const HOME_TITLE = "SlideSage: presentations from an outline you approve";
export const HOME_DESCRIPTION =
	"SlideSage turns a short description into an editable presentation, with an outline you review first and web sources you approve. Export to PowerPoint or share a link.";
/** ISO date of the last change to this copy, for the sitemap. */
export const HOME_UPDATED = "2026-12-23";

const link = (page: { path: string; title: string }) =>
	`<h3><a href="${page.path}">${escapeHtml(page.title)}</a></h3>`;

const templates = () =>
	TEMPLATE_PAGES.map(
		(page) =>
			`<li>${renderTemplateSlide(page.deck?.templateId ?? "", 1, page.deck?.audience)}${link(page)}</li>`,
	).join("\n");

const guides = () =>
	GUIDES.map((page) => `<li>${link(page)}<p>${escapeHtml(page.description)}</p></li>`).join("\n");

export const renderHome = () => `<section>
	<h1>Presentations from an outline you approve</h1>
	<p class="home-lead">Describe the talk you have to give. SlideSage plans one point per slide, lets you fix the plan, then drafts a deck you can edit, export to PowerPoint or share as a link.</p>
	<p>It is deliberately not a one-click generator. You see the sources before they are used and the outline before any slide is written, because an argument is quicker to fix as ten sentences than as ten slides.</p>
	<div class="home-actions"><a class="home-cta" href="/sign-up">Create an account</a><a href="/templates">See the templates</a></div>
</section>
<section>
	<h2>How it works</h2>
	<ol class="home-grid home-steps">
		<li><h3>1. Describe the talk</h3><p>Say who it is for and what you need from them. Pick a slide count from 5 to 40, a level of detail, a tone and a template.</p></li>
		<li><h3>2. Check the sources</h3><p>Turn on web research and SlideSage shows you what it found. Remove anything you don't trust. The deck can cite only what you keep.</p></li>
		<li><h3>3. Fix the outline</h3><p>Every slide starts as a single takeaway. Reorder, rewrite, add or delete them until the argument holds up when read in order.</p></li>
		<li><h3>4. Edit the deck</h3><p>Change any text, layout or photo, or ask for a revision. Then export a PowerPoint file or send a read-only link you can revoke.</p></li>
	</ol>
</section>
<section>
	<h2>What the slides look like</h2>
	<p>This one comes from the <a href="/templates/lesson-plan">lesson plan</a> starter deck. It names three things, next to a photo where you can see all three, and stops there.</p>
	${renderTemplateSlide("grove-lesson", 2)}
</section>
<section>
	<h2>Six decks to start from</h2>
	<p>Each starter deck is a complete five-slide story. You can read every slide here, with notes on why it works and what to change, without an account.</p>
	<ul class="home-grid">
${templates()}
	</ul>
</section>
<section>
	<h2>Guides to giving a better talk</h2>
	<p>Most of this advice works in any slide tool.</p>
	<ul class="home-grid">
${guides()}
	</ul>
</section>
<section>
	<h2>What it costs</h2>
	<p>SlideSage runs on points. At the default settings a deck costs about one point per slide, and each web search costs one. New accounts start with a small balance, and you can buy more when you need them. You can also connect your own OpenAI, Google Gemini or Anthropic key and generate without spending points.</p>
	<p>Your decks are private unless you create a share link. The <a href="/about">about page</a> explains how the service is paid for, and the <a href="/privacy">privacy policy</a> lists what is stored and who processes it.</p>
</section>`;
