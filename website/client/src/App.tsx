import { Route, Switch } from "wouter";
import Home from "./pages/Home";
import Mac from "./pages/Mac";
import Orders from "./pages/Orders";
import Terms from "./pages/Terms";
import Privacy from "./pages/Privacy";
import NotFound from "./pages/NotFound";
import ProductPage from "./pages/ProductPage";
import { PRODUCT_PATHS } from "@shared/seo";
import ErrorBoundary from "./components/ErrorBoundary";
import { useMetaPixelPageViews } from "./lib/meta-pixel";

export default function App() {
  useMetaPixelPageViews();
  return (
    <ErrorBoundary>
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
    </ErrorBoundary>
  );
}
