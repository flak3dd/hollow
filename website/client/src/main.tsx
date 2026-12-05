import { createRoot, hydrateRoot } from "react-dom/client";
import App, { preloadRouteModule } from "./App";
import "./index.css";

async function bootstrap() {
  const rootEl = document.getElementById("root")!;
  const pathname = window.location.pathname || "/";
  await preloadRouteModule(pathname);

  const hasPrerenderedMarkup =
    pathname !== "/orders" &&
    rootEl.firstElementChild !== null &&
    !rootEl.querySelector(".fallback");

  if (hasPrerenderedMarkup) {
    hydrateRoot(rootEl, <App />);
  } else {
    createRoot(rootEl).render(<App />);
  }
}

void bootstrap();
