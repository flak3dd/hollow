import { Route, Switch } from "wouter";
import Home from "./pages/Home";
import Orders from "./pages/Orders";
import NotFound from "./pages/NotFound";
import ErrorBoundary from "./components/ErrorBoundary";

export default function App() {
  return <ErrorBoundary><Switch><Route path="/" component={Home}/><Route path="/orders" component={Orders}/><Route path="/404" component={NotFound}/><Route component={NotFound}/></Switch></ErrorBoundary>;
}
