import { authorized } from "./storage";

export interface Sender {
	email: string;
	name: string;
}

const MAX_BODY_BYTES = 64 * 1024;
// Mirrors Go's net/mail acceptance closely enough to reject lists and headers.
const ADDRESS = /^[^\s@<>,;"]+@[^\s@<>,;"]+\.[^\s@<>,;"]+$/;

// Containers reach Cloudflare Email Service only through this route. The
// Worker fixes the sender, so a leaked token cannot spoof another address,
// and each request carries exactly one recipient.
export async function email(
	request: Request,
	binding: SendEmail,
	token: string | undefined,
	from: Sender,
): Promise<Response> {
	if (!token || token.length < 32 || !(await authorized(request, token))) {
		return new Response(null, { status: 404 });
	}
	if (request.method !== "POST") return new Response(null, { status: 405 });
	const length = Number(request.headers.get("Content-Length") ?? "0");
	if (!Number.isSafeInteger(length) || length > MAX_BODY_BYTES) {
		return new Response(null, { status: 413 });
	}
	let message: unknown;
	try {
		message = await request.json();
	} catch {
		return failure(400, "E_VALIDATION_ERROR", "Body must be JSON");
	}
	if (!valid(message)) {
		return failure(400, "E_VALIDATION_ERROR", "Expected to, subject, html, and text strings");
	}
	try {
		const result = await binding.send({
			from,
			to: message.to,
			subject: message.subject,
			html: message.html,
			text: message.text,
		});
		return Response.json({ messageId: result.messageId });
	} catch (error) {
		const raw = error instanceof Error ? (error as Error & { code?: unknown }).code : undefined;
		const code = typeof raw === "string" ? raw : "E_INTERNAL_SERVER_ERROR";
		const detail =
			error instanceof Error ? error.message : "Email Service rejected the message";
		const status =
			code === "E_RATE_LIMIT_EXCEEDED" || code === "E_DAILY_LIMIT_EXCEEDED" ? 429 : 502;
		return failure(status, code, detail);
	}
}

function valid(
	value: unknown,
): value is { to: string; subject: string; html: string; text: string } {
	if (!value || typeof value !== "object" || Array.isArray(value)) return false;
	const message = value as Record<string, unknown>;
	return (
		typeof message["to"] === "string" &&
		ADDRESS.test(message["to"]) &&
		typeof message["subject"] === "string" &&
		message["subject"].length > 0 &&
		typeof message["html"] === "string" &&
		typeof message["text"] === "string"
	);
}

function failure(status: number, code: string, message: string): Response {
	return Response.json({ code, message }, { status });
}
