import type { UpdateProfileRequest } from "@slidesage/types";
import { useAuth } from "@slidesage/ui";
import {
	type PrivacyChoices,
	PrivacySettings as PrivacySettingsView,
} from "@slidesage/ui/components/Settings/PrivacySettings";
import { API_URL, readJsonResponse } from "@slidesage/ui/lib/api";

export function PrivacySettings() {
	const { user, refreshSession } = useAuth();

	const save = async (change: Partial<PrivacyChoices>) => {
		const body: UpdateProfileRequest = change;
		const response = await fetch(`${API_URL}/profile`, {
			method: "PUT",
			headers: { "Content-Type": "application/json" },
			credentials: "include",
			body: JSON.stringify(body),
		});
		if (!response.ok) {
			const result = await readJsonResponse<{ error?: { message?: string } }>(response);
			throw new Error(result?.error?.message || "Failed to update privacy settings");
		}
		await refreshSession({ force: true });
	};

	const value = user
		? {
				diagnosticsEnabled: user.diagnosticsEnabled !== false,
				personalizedAds: user.personalizedAds !== false,
			}
		: undefined;

	return <PrivacySettingsView value={value} onSave={save} />;
}
