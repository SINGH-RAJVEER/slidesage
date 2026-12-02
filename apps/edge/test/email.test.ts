import { describe, expect, test } from "bun:test";
import { email } from "../src/email";

const token = "test-email-token-with-at-least-32-characters";
const from = { email: "noreply@slidesage.app", name: "Slide Sage" };
const message = { to: "user@example.com", subject: "Code", html: "<p>1</p>", text: "1" };

function post(body: unknown, authorization = `Bearer ${token}`): Request {
	return new Request("https://api.slidesage.app/__email", {
		method: "POST",
		headers: { Authorization: authorization, "Content-Type": "application/json" },
		body: JSON.stringify(body),
	});
}

function binding(send: SendEmail["send"]): SendEmail {
	return { send } as SendEmail;
}

describe("email gateway", () => {
	test("sends one message from the fixed sender", async () => {
		const sent: unknown[] = [];
		const response = await email(
			post({ ...message, from: "attacker@example.com" }),
			binding(async (input) => {
				sent.push(input);
				return { messageId: "id-1" };
			}),
			token,
			from,
		);
		expect(response.status).toBe(200);
		expect(await response.json()).toEqual({ messageId: "id-1" });
		expect(sent).toEqual([{ ...message, from }]);
	});

	test("hides itself without the token", async () => {
		const send = binding(async () => {
			throw new Error("must not send");
		});
		expect((await email(post(message, "Bearer wrong"), send, token, from)).status).toBe(404);
		expect((await email(post(message), send, undefined, from)).status).toBe(404);
	});

	test("rejects recipient lists", async () => {
		const send = binding(async () => {
			throw new Error("must not send");
		});
		const response = await email(
			post({ ...message, to: "a@example.com,b@example.com" }),
			send,
			token,
			from,
		);
		expect(response.status).toBe(400);
	});

	test("reports the Email Service error code", async () => {
		const response = await email(
			post(message),
			binding(async () => {
				throw Object.assign(new Error("Sender domain is not configured"), {
					code: "E_SENDER_DOMAIN_NOT_CONFIGURED",
				});
			}),
			token,
			from,
		);
		expect(response.status).toBe(502);
		expect(await response.json()).toEqual({
			code: "E_SENDER_DOMAIN_NOT_CONFIGURED",
			message: "Sender domain is not configured",
		});
	});
});
