import { Button } from "@slidesage/ui/components/button";
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from "@slidesage/ui/components/dialog";
import { Input } from "@slidesage/ui/components/input";
import {
	isPasskeyCancellation,
	type Passkey,
	passkeys as passkeyClient,
	passkeysSupported,
} from "@slidesage/ui/lib/auth-client";
import { type FormEvent, useEffect, useState } from "react";

const inputClassName =
	"h-auto w-full rounded-lg bg-white/10 border border-white/15 px-4 py-3 text-white placeholder:text-white/40 focus:outline-none focus:ring-2 focus:ring-white/20";

function formatDate(value: string) {
	return new Date(value).toLocaleDateString();
}

interface PasskeysSectionProps {
	onError: (message: string) => void;
	onSuccess: (message: string) => void;
}

/** Lists the account's passkeys and adds or removes them. Hidden where WebAuthn is unsupported. */
export function PasskeysSection({ onError, onSuccess }: PasskeysSectionProps) {
	const [supported] = useState(passkeysSupported);
	const [available, setAvailable] = useState(false);
	const [items, setItems] = useState<Passkey[]>([]);
	const [adding, setAdding] = useState(false);
	const [name, setName] = useState("");
	const [busy, setBusy] = useState(false);
	const [removing, setRemoving] = useState<Passkey | null>(null);

	useEffect(() => {
		if (!supported) return;
		let active = true;
		passkeyClient
			.list()
			.then((result) => {
				if (!active) return;
				setAvailable(result.available);
				setItems(result.passkeys);
			})
			.catch(() => {
				// The section stays hidden when the list cannot load.
			});
		return () => {
			active = false;
		};
	}, [supported]);

	if (!supported || !available) return null;

	const handleAdd = async (event: FormEvent<HTMLFormElement>) => {
		event.preventDefault();
		setBusy(true);
		try {
			const { passkey } = await passkeyClient.register({ name: name.trim() });
			setItems((current) => [...current, passkey]);
			setAdding(false);
			setName("");
			onSuccess("Passkey added");
		} catch (err) {
			if (isPasskeyCancellation(err)) return;
			onError(err instanceof Error ? err.message : "Failed to add passkey");
		} finally {
			setBusy(false);
		}
	};

	const handleRemove = async (passkey: Passkey) => {
		setRemoving(null);
		setBusy(true);
		try {
			await passkeyClient.remove(passkey.id);
			setItems((current) => current.filter((item) => item.id !== passkey.id));
			onSuccess("Passkey removed");
		} catch (err) {
			onError(err instanceof Error ? err.message : "Failed to remove passkey");
		} finally {
			setBusy(false);
		}
	};

	return (
		<div className="border-t border-white/10 py-8">
			<div className="flex items-center justify-between mb-4">
				<h2 className="text-lg font-semibold text-white">Passkeys</h2>
				{!adding ? (
					<Button
						type="button"
						variant="ghost"
						size="sm"
						onClick={() => setAdding(true)}
						disabled={busy}
						className="text-white/60 hover:text-white"
					>
						Add passkey
					</Button>
				) : null}
			</div>

			{adding ? (
				<form className="mb-4 space-y-4" onSubmit={handleAdd}>
					<div className="space-y-2">
						<label htmlFor="passkey-name" className="text-sm font-medium text-white/80">
							Name
						</label>
						<Input
							id="passkey-name"
							type="text"
							value={name}
							onChange={(event) => setName(event.target.value)}
							className={inputClassName}
							placeholder="For example, Work laptop"
							maxLength={100}
							disabled={busy}
						/>
					</div>
					<div className="flex gap-2">
						<Button
							type="submit"
							disabled={busy}
							className="flex-1 rounded-lg bg-white font-semibold text-black hover:bg-white/90"
						>
							{busy ? "Waiting for passkey..." : "Create passkey"}
						</Button>
						<Button
							type="button"
							variant="secondary"
							disabled={busy}
							onClick={() => {
								setAdding(false);
								setName("");
							}}
							className="flex-1 rounded-lg bg-white/10 font-semibold text-white hover:bg-white/20"
						>
							Cancel
						</Button>
					</div>
				</form>
			) : null}

			{items.length === 0 ? (
				<p className="text-white/60">
					No passkeys yet. Add one to sign in with your fingerprint, face, or screen lock.
				</p>
			) : (
				<ul className="space-y-3">
					{items.map((passkey) => (
						<li key={passkey.id} className="flex items-center justify-between gap-4">
							<div className="min-w-0">
								<p className="truncate text-white">{passkey.name}</p>
								<p className="text-xs text-white/50">
									Added {formatDate(passkey.createdAt)}
									{passkey.lastUsedAt
										? `, last used ${formatDate(passkey.lastUsedAt)}`
										: ""}
								</p>
							</div>
							<Button
								type="button"
								variant="ghost"
								size="sm"
								onClick={() => setRemoving(passkey)}
								disabled={busy}
								className="shrink-0 text-white/60 hover:text-white"
							>
								Remove
							</Button>
						</li>
					))}
				</ul>
			)}

			<Dialog
				open={removing !== null}
				onOpenChange={(open) => {
					if (!open) setRemoving(null);
				}}
			>
				<DialogContent className="sm:max-w-md">
					<DialogHeader>
						<DialogTitle>Remove this passkey?</DialogTitle>
						<DialogDescription>
							{removing?.name} will no longer sign you in. The device may keep showing
							it until you delete it there too.
						</DialogDescription>
					</DialogHeader>
					<DialogFooter>
						<Button variant="outline" onClick={() => setRemoving(null)}>
							Cancel
						</Button>
						<Button
							variant="destructive"
							onClick={() => {
								if (removing) void handleRemove(removing);
							}}
						>
							Remove
						</Button>
					</DialogFooter>
				</DialogContent>
			</Dialog>
		</div>
	);
}
