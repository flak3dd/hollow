import { lazy, Suspense, type ComponentType, type ReactElement } from "react";
import { Route, Switch } from "wouter";
import { PRODUCT_PATHS } from "@shared/seo";
import ErrorBoundary from "./components/ErrorBoundary";
import { useMetaPixelPageViews } from "./lib/meta-pixel";

type PreloadableComponent<P extends object = object> = ((
  props: P
) => ReactElement) & {
  preload: () => Promise<void>;
};

function preloadableLazy<P extends object = object>(
  loader: () => Promise<{ default: ComponentType<P> }>
): PreloadableComponent<P> {
  let Loaded: ComponentType<P> | null = null;
  const Lazy = lazy(async () => {
    const mod = await loader();
    Loaded = mod.default;
    return mod;
  });
  const Component = ((props: P) =>
    Loaded ? (
      <Loaded {...props} />
    ) : (
      <Lazy {...props} />
    )) as PreloadableComponent<P>;
  Component.preload = async () => {
    if (!Loaded) {
      const mod = await loader();
      Loaded = mod.default;
    }
  };
  return Component;
}

const Home = preloadableLazy(() => import("./pages/Home"));
const Mac = preloadableLazy(() => import("./pages/Mac"));
const Orders = preloadableLazy(() => import("./pages/Orders"));
const Terms = preloadableLazy(() => import("./pages/Terms"));
const Privacy = preloadableLazy(() => import("./pages/Privacy"));
const NotFound = preloadableLazy(() => import("./pages/NotFound"));
const ProductPage = preloadableLazy<{ path: string }>(
  () => import("./pages/ProductPage")
);

export async function preloadRouteModule(pathname: string): Promise<void> {
  const clean =
    pathname.length > 1 && pathname.endsWith("/")
      ? pathname.slice(0, -1)
      : pathname || "/";
  switch (clean) {
    case "/":
      return Home.preload();
    case "/orders":
      return Orders.preload();
    case "/terms":
      return Terms.preload();
    case "/privacy":
      return Privacy.preload();
    case "/antidetect-browser-for-mac":
      return Mac.preload();
    case "/404":
      return NotFound.preload();
    default:
      if ((PRODUCT_PATHS as readonly string[]).includes(clean)) {
        return ProductPage.preload();
      }
      return NotFound.preload();
  }
}

export default function App() {
  useMetaPixelPageViews();
  return (
    <ErrorBoundary>
      <Suspense fallback={null}>
        <Switch>
          <Route path="/" component={Home} />
          <Route path="/orders" component={Orders} />
          <Route path="/terms" component={Terms} />
          <Route path="/privacy" component={Privacy} />
          <Route path="/antidetect-browser-for-mac" component={Mac} />
          {PRODUCT_PATHS.map(path => (
            <Route key={path} path={path}>
              <ProductPage path={path} />
            </Route>
          ))}
          <Route path="/404" component={NotFound} />
          <Route component={NotFound} />
        </Switch>
      </Suspense>
    </ErrorBoundary>
  );
}
