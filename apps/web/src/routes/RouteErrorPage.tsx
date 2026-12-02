import { Button } from "@slidesage/ui/components/button";
import { isRouteErrorResponse, Link, useRouteError } from "react-router-dom";

export default function RouteErrorPage() {
	const error = useRouteError();

	const title = isRouteErrorResponse(error)
		? `${error.status} ${error.statusText}`
		: "Something went wrong";

	const message = isRouteErrorResponse(error)
		? typeof error.data === "string"
			? error.data
			: "The page failed to load."
		: error instanceof Error
			? error.message
			: "Unexpected error.";

	return (
		<main className="flex min-h-screen flex-col items-center justify-center px-6 text-center">
			<h1 className="font-serif text-4xl text-[#f3ead5]">{title}</h1>
			<p className="mt-4 max-w-xl break-words text-white/60">{message}</p>
			<div className="mt-8 flex flex-wrap items-center justify-center gap-3">
				<Button asChild variant="secondary">
					<Link to="/">Back to Home</Link>
				</Button>
				<Button
					variant="ghost"
					className="text-white/60 hover:text-white"
					onClick={() => window.location.reload()}
				>
					Reload
				</Button>
			</div>
		</main>
	);
}
