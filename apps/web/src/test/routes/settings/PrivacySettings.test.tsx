/// <reference lib="dom" />

import { expect, it, mock } from "bun:test";
import { fireEvent, render, waitFor } from "@testing-library/react";

const refreshSession = mock(async () => {});
const authState = {
	user: { diagnosticsEnabled: true, personalizedAds: true },
};

mock.module("@slidesage/ui/context/AuthContext", () => ({
	useAuth: () => ({
		user: authState.user,
		loading: false,
		isSignedIn: true,
		refreshSession,
		signOut: async () => {},
	}),
}));

const putBody: Array<string | undefined> = [];

const { PrivacySettings } = await import("../../../routes/settings/PrivacySettings");

it("keeps strictly necessary telemetry on and saves an optional choice", async () => {
	const originalFetch = globalThis.fetch;
	globalThis.fetch = mock(async (_input: RequestInfo | URL, init?: RequestInit) => {
		putBody.push(String(init?.body));
		return Response.json({ user: { ...authState.user, diagnosticsEnabled: false } });
	}) as unknown as typeof fetch;

	try {
		const view = render(<PrivacySettings />);
		expect(view.getByRole("switch", { name: "Strictly necessary telemetry" })).toBeDisabled();

		fireEvent.click(view.getByRole("switch", { name: "Diagnostics" }));

		await waitFor(() => expect(putBody).toHaveLength(1));
		expect(JSON.parse(putBody[0] ?? "{}")).toEqual({ diagnosticsEnabled: false });
		expect(refreshSession).toHaveBeenCalledWith({ force: true });
	} finally {
		globalThis.fetch = originalFetch;
	}
});
