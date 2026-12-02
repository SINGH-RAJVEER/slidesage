import { LoadingScreen } from "@slidesage/ui/components/loading-screen";
import type { ComponentType } from "react";
import { createBrowserRouter } from "react-router-dom";
import NotFoundPage from "../../routes/NotFoundPage";
import RouteErrorPage from "../../routes/RouteErrorPage";
import EntranceRoute from "./EntranceRoute";
import RequireSignedInLayout from "./RequireSignedInLayout";
import RootLayout from "./RootLayout";
import { routeModules } from "./route-modules";

function lazyRoute<T extends { default: ComponentType }>(importer: () => Promise<T>) {
	return async () => {
		const mod = await importer();
		return { Component: mod.default };
	};
}

export const router = createBrowserRouter([
	{
		element: <RootLayout />,
		errorElement: <RouteErrorPage />,
		hydrateFallbackElement: <LoadingScreen label="Loading page" />,
		children: [
			{ index: true, element: <EntranceRoute /> },
			/* the landing page is always public, so a signed-in user can still
			   reach it even when it is not their default page */
			{ path: "landing", lazy: lazyRoute(routeModules.landing) },
			/* the auth pages load on demand, so a first visit to the landing page
			   downloads none of their code */
			{ path: "sign-in/*", lazy: lazyRoute(routeModules.signIn) },
			{ path: "sign-in/verify", lazy: lazyRoute(routeModules.verifyEmail) },
			{ path: "sign-in/create-password", lazy: lazyRoute(routeModules.createPassword) },
			{ path: "sign-up/*", lazy: lazyRoute(routeModules.signUp) },
			{ path: "sign-up/verify-email", lazy: lazyRoute(routeModules.verifyEmail) },
			{ path: "forgot-password", lazy: lazyRoute(routeModules.forgotPassword) },
			{ path: "reset-password", lazy: lazyRoute(routeModules.resetPassword) },
			/* share links open without an account */
			{
				path: "s/:token",
				lazy: lazyRoute(routeModules.shared),
			},
			{
				element: <RequireSignedInLayout />,
				children: [
					{ path: "profile", lazy: lazyRoute(routeModules.profile) },
					{ path: "settings", lazy: lazyRoute(routeModules.settings) },
					{
						path: "feedback",
						lazy: lazyRoute(() => import("../../routes/feedback/FeedbackPage")),
					},
					{
						path: "generate",
						lazy: lazyRoute(routeModules.generate),
					},
					{
						path: "generate/outline",
						lazy: lazyRoute(routeModules.outline),
					},
					{
						path: "generate/research",
						lazy: lazyRoute(routeModules.research),
					},
					{
						path: "marketplace",
						lazy: lazyRoute(routeModules.marketplace),
					},
					{
						path: "marketplace/:marketplaceId/preview",
						lazy: lazyRoute(routeModules.marketplacePreview),
					},
					{
						path: "presentations",
						lazy: lazyRoute(routeModules.presentations),
					},
					{
						path: "presentations/:presentationId",
						lazy: lazyRoute(routeModules.presentation),
					},
					{
						path: "presentation-error",
						lazy: lazyRoute(routeModules.presentationError),
					},
					{
						path: "purchase",
						lazy: lazyRoute(routeModules.purchase),
					},
				],
			},
			{ path: "*", element: <NotFoundPage /> },
		],
	},
]);
