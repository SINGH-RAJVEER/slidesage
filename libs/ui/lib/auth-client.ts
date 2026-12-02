import {
	browserSupportsWebAuthn,
	type PublicKeyCredentialCreationOptionsJSON,
	type PublicKeyCredentialRequestOptionsJSON,
	startAuthentication,
	startRegistration,
} from "@simplewebauthn/browser";
import { API_URL } from "./api";

export interface AuthUser {
	id: string;
	name: string | null;
	email: string;
	emailVerified: boolean;
	image: string | null;
	slideTokens: number;
	createdAt: string;
	updatedAt: string;
}

export interface AuthSession {
	id: string;
	token: string;
	userId: string;
	expiresAt: string;
}

export interface EmailSignInResult {
	redirect: boolean;
	token: string;
	url: string | null;
	user: AuthUser;
}

export interface SignInOptionsResult {
	hasPassword: boolean;
}

export interface EmailOtpSignInResult {
	token: string;
	user: AuthUser;
}

export interface EmailSignUpResult {
	user: AuthUser;
}

export interface VerifyEmailResult {
	status: boolean;
	token: string;
	user: AuthUser;
}

export interface SocialSignInResult {
	url: string;
	redirect: boolean;
}

export interface SuccessResult {
	success: true;
}

export class AuthError extends Error {
	readonly code: string | undefined;
	readonly status: number;

	constructor(message: string, status: number, code?: string) {
		super(message);
		this.name = "AuthError";
		this.code = code;
		this.status = status;
	}
}

export function isAuthError(value: unknown): value is AuthError {
	return (
		typeof value === "object" &&
		value !== null &&
		value instanceof Error &&
		typeof (value as { code?: unknown }).code === "string"
	);
}

function extractErrorMessage(data: unknown, status: number): { message: string; code?: string } {
	if (data && typeof data === "object") {
		const body = data as Record<string, unknown>;
		if (body["error"] && typeof body["error"] === "object") {
			const detail = body["error"] as Record<string, unknown>;
			if (typeof detail["message"] === "string") {
				const code = typeof detail["code"] === "string" ? detail["code"] : undefined;
				return { message: detail["message"], code };
			}
		}
		if (typeof body["message"] === "string") {
			const code = typeof body["code"] === "string" ? body["code"] : undefined;
			return { message: body["message"], code };
		}
	}
	return { message: `Request failed with status ${status}` };
}

async function request<T>(
	path: string,
	options: { method: string; body?: unknown; keepalive?: boolean },
): Promise<T> {
	const response = await fetch(`${API_URL}${path}`, {
		method: options.method,
		headers: { "Content-Type": "application/json" },
		credentials: "include",
		keepalive: options.keepalive === true,
		body: options.body === undefined ? undefined : JSON.stringify(options.body),
	});
	if (!response.ok) {
		const data = await response.json().catch(() => null);
		const { message, code } = extractErrorMessage(data, response.status);
		throw new AuthError(message, response.status, code);
	}
	return (await response.json()) as T;
}

function post<T>(path: string, body?: unknown, options: { keepalive?: boolean } = {}): Promise<T> {
	return request<T>(path, { method: "POST", body, keepalive: options.keepalive === true });
}

export const auth = {
	signUpEmail(input: {
		name: string;
		email: string;
		password?: string;
	}): Promise<EmailSignUpResult> {
		return post<EmailSignUpResult>("/auth/sign-up/email", input);
	},

	signInEmail(input: {
		email: string;
		password: string;
		rememberMe: boolean;
	}): Promise<EmailSignInResult> {
		return post<EmailSignInResult>("/auth/sign-in/email", input);
	},

	sendVerificationOtp(input: { email: string; type?: string }): Promise<SuccessResult> {
		return post<SuccessResult>("/auth/email-otp/send-verification-otp", input);
	},

	sendSignInOtp(input: { email: string }): Promise<SuccessResult> {
		return post<SuccessResult>("/auth/email-otp/send-verification-otp", {
			email: input.email,
			type: "sign-in",
		});
	},

	signInOptions(input: { email: string }): Promise<SignInOptionsResult> {
		return post<SignInOptionsResult>("/auth/sign-in/options", input);
	},

	signInEmailOtp(input: {
		email: string;
		otp: string;
		password?: string;
		rememberMe: boolean;
	}): Promise<EmailOtpSignInResult> {
		return post<EmailOtpSignInResult>("/auth/sign-in/email-otp", input);
	},

	verifyEmail(input: { email: string; otp: string }): Promise<VerifyEmailResult> {
		return post<VerifyEmailResult>("/auth/email-otp/verify-email", input);
	},

	requestPasswordReset(input: { email: string }): Promise<SuccessResult> {
		return post<SuccessResult>("/auth/email-otp/request-password-reset", input);
	},

	resetPassword(input: { email: string; otp: string; password: string }): Promise<SuccessResult> {
		return post<SuccessResult>("/auth/email-otp/reset-password", input);
	},

	signOut(): Promise<SuccessResult> {
		// keepalive keeps the cookie-clearing request alive across the redirect that follows it.
		return post<SuccessResult>("/auth/sign-out", undefined, { keepalive: true });
	},

	startSocialSignIn(
		provider: "google" | "github",
		callbackURL: string,
	): Promise<SocialSignInResult> {
		return post<SocialSignInResult>("/auth/sign-in/social", { provider, callbackURL });
	},
};

export interface Passkey {
	id: string;
	name: string;
	createdAt: string;
	lastUsedAt: string | null;
}

export interface PasskeyList {
	passkeys: Passkey[];
	available: boolean;
}

interface PasskeyChallenge<T> {
	challengeId: string;
	options: T;
}

export function passkeysSupported(): boolean {
	return browserSupportsWebAuthn();
}

export const passkeys = {
	/** Runs a discoverable sign-in: the browser offers every passkey it holds for this site. */
	async signIn(input: { rememberMe: boolean }): Promise<EmailOtpSignInResult> {
		const { challengeId, options } = await post<
			PasskeyChallenge<PublicKeyCredentialRequestOptionsJSON>
		>("/auth/sign-in/passkey/options");
		const credential = await startAuthentication({ optionsJSON: options });
		return post<EmailOtpSignInResult>("/auth/sign-in/passkey", {
			challengeId,
			credential,
			rememberMe: input.rememberMe,
		});
	},

	list(): Promise<PasskeyList> {
		return request<PasskeyList>("/profile/passkeys", { method: "GET" });
	},

	async register(input: { name: string }): Promise<{ passkey: Passkey }> {
		const { challengeId, options } = await post<
			PasskeyChallenge<PublicKeyCredentialCreationOptionsJSON>
		>("/profile/passkeys/options");
		const credential = await startRegistration({ optionsJSON: options });
		return post<{ passkey: Passkey }>("/profile/passkeys", {
			challengeId,
			name: input.name,
			credential,
		});
	},

	remove(id: string): Promise<SuccessResult> {
		return request<SuccessResult>(`/profile/passkeys/${encodeURIComponent(id)}`, {
			method: "DELETE",
		});
	},
};

/** True when the person dismissed or cancelled the browser's passkey prompt. */
export function isPasskeyCancellation(value: unknown): boolean {
	return value instanceof Error && value.name === "NotAllowedError";
}
