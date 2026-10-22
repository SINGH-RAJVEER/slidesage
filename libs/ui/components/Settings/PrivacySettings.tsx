import { FloatingNotice } from "@slidesage/ui/components/FloatingNotice";
import { Switch } from "@slidesage/ui/components/switch";
import { type ReactNode, useEffect, useState } from "react";

export interface PrivacyChoices {
	diagnosticsEnabled: boolean;
	personalizedAds: boolean;
}

type PrivacyChoice = keyof PrivacyChoices;

const OPTIONAL_TELEMETRY: Array<{ id: PrivacyChoice; label: string; description: string }> = [
	{
		id: "diagnosticsEnabled",
		label: "Diagnostics",
		description:
			"Detailed traces of your requests and presentation generations, used to find the cause of failures and slow pages.",
	},
	{
		id: "personalizedAds",
		label: "Personalized ads",
		description:
			"Lets Google AdSense use cookies to tailor the ads you see. When off, ads follow the page instead. Applies from the next page load.",
	},
];

interface PrivacySettingsProps {
	value: PrivacyChoices | undefined;
	onSave: (change: Partial<PrivacyChoices>) => Promise<void>;
}

export function PrivacySettings({ value, onSave }: PrivacySettingsProps) {
	const [busy, setBusy] = useState<PrivacyChoice | null>(null);
	const [optimistic, setOptimistic] = useState<Partial<PrivacyChoices>>({});
	const [error, setError] = useState<string | null>(null);
	const [message, setMessage] = useState<string | null>(null);

	useEffect(() => {
		return () => {
			setError(null);
			setMessage(null);
		};
	}, []);

	const change = async (choice: PrivacyChoice, enabled: boolean) => {
		setBusy(choice);
		setError(null);
		setMessage(null);
		setOptimistic({ [choice]: enabled });
		try {
			await onSave({ [choice]: enabled });
			setMessage("Privacy settings updated.");
		} catch (saveError) {
			setError(saveError instanceof Error ? saveError.message : String(saveError));
		} finally {
			setOptimistic({});
			setBusy(null);
		}
	};

	return (
		<section>
			<div className="flex items-center gap-2 text-xs font-semibold uppercase tracking-[0.18em] text-white/45">
				Privacy
			</div>
			<h2 className="mt-2 text-lg font-semibold text-white">What SlideSage collects</h2>
			<div className="mt-4 divide-y divide-white/10">
				<PrivacyRow
					label="Strictly necessary"
					description="Request and error logs, aggregate usage metrics, and billing records. These keep SlideSage secure, running, and billed correctly, so they cannot be turned off."
				>
					<Switch aria-label="Strictly necessary telemetry" checked disabled />
				</PrivacyRow>
				{OPTIONAL_TELEMETRY.map((option) => (
					<PrivacyRow key={option.id} label={option.label} description={option.description}>
						<Switch
							aria-label={option.label}
							checked={optimistic[option.id] ?? value?.[option.id] ?? true}
							disabled={!value || busy !== null}
							onCheckedChange={(enabled) => void change(option.id, enabled)}
						/>
					</PrivacyRow>
				))}
			</div>
			<FloatingNotice
				error={error}
				success={message}
				onDismiss={() => {
					setError(null);
					setMessage(null);
				}}
			/>
		</section>
	);
}

interface PrivacyRowProps {
	label: string;
	description: string;
	children: ReactNode;
}

function PrivacyRow({ label, description, children }: PrivacyRowProps) {
	return (
		<div className="flex items-start justify-between gap-6 py-4">
			<div>
				<div className="text-sm font-medium text-white">{label}</div>
				<p className="mt-1 text-sm text-white/55">{description}</p>
			</div>
			<div className="pt-0.5">{children}</div>
		</div>
	);
}
