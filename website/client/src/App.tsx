import { lazy, Suspense } from "react";
import { Route, Switch } from "wouter";
import Home from "./pages/Home";
import { PRODUCT_PATHS } from "@shared/seo";
import ErrorBoundary from "./components/ErrorBoundary";
import { useMetaPixelPageViews } from "./lib/meta-pixel";

const Mac = lazy(() => import("./pages/Mac"));
const Orders = lazy(() => import("./pages/Orders"));
const Terms = lazy(() => import("./pages/Terms"));
const Privacy = lazy(() => import("./pages/Privacy"));
const NotFound = lazy(() => import("./pages/NotFound"));
const ProductPage = lazy(() => import("./pages/ProductPage"));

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
