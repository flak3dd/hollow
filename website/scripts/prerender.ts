import fs from "node:fs";
import path from "node:path";
import { createServer } from "vite";
import { robotsTxt, sitemapXml } from "../shared/seo";

process.env.HOLLOW_PRERENDER = "1";

const websiteRoot = path.resolve(import.meta.dirname, "..");
const distDir = path.join(websiteRoot, "dist", "public");
const publicDir = path.join(websiteRoot, "client", "public");

const vite = await createServer({
  configFile: path.join(websiteRoot, "vite.config.ts"),
  server: { middlewareMode: true },
  appType: "custom",
  logLevel: "error",
});

try {
  const mod = (await vite.ssrLoadModule("/src/prerender.tsx")) as {
    PRERENDER_OUTPUTS: { path: string; outfile: string }[];
    renderRouteMarkup: (path: string) => string;
    applyDocumentShell: (shell: string, path: string, markup: string) => string;
  };
  const shellPath = path.join(websiteRoot, "dist/document-shell.html");
  const fallbackShellPath = path.join(distDir, "index.html");
  const shell = fs.readFileSync(
    fs.existsSync(shellPath) ? shellPath : fallbackShellPath,
    "utf8"
  );
  if (!shell.includes('class="fallback"') || shell.includes('class="site"')) {
    throw new Error(
      "Document shell looks already prerendered; run `vite build` before scripts/prerender.ts"
    );
  }
  for (const route of mod.PRERENDER_OUTPUTS) {
    const markup = mod.renderRouteMarkup(route.path);
    if (!markup.trim())
      throw new Error(`Prerender produced empty markup for ${route.path}`);
    if (
      route.path !== "/" &&
      markup.includes("Separate browser profiles you can actually verify")
    ) {
      throw new Error(
        `Prerendered ${route.path} unexpectedly rendered the homepage`
      );
    }
    const html = mod.applyDocumentShell(shell, route.path, markup);
    if (
      route.path !== "/" &&
      html.includes("Separate browser profiles you can actually verify")
    ) {
      throw new Error(
        `applyDocumentShell left the homepage hero in ${route.path}`
      );
    }
    const outfile = path.join(distDir, route.outfile);
    fs.mkdirSync(path.dirname(outfile), { recursive: true });
    fs.writeFileSync(outfile, html);
  }

  const robots = robotsTxt();
  const sitemap = sitemapXml();
  fs.writeFileSync(path.join(distDir, "robots.txt"), robots);
  fs.writeFileSync(path.join(distDir, "sitemap.xml"), sitemap);
  fs.writeFileSync(path.join(publicDir, "robots.txt"), robots);
  fs.writeFileSync(path.join(publicDir, "sitemap.xml"), sitemap);
} finally {
  await vite.close();
}
