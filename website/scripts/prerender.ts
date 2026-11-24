import fs from "node:fs";
import path from "node:path";
import { createServer } from "vite";
import { robotsTxt, sitemapXml } from "../shared/seo";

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
  const shell = fs.readFileSync(path.join(distDir, "index.html"), "utf8");
  for (const route of mod.PRERENDER_OUTPUTS) {
    const markup = mod.renderRouteMarkup(route.path);
    if (!markup.trim())
      throw new Error(`Prerender produced empty markup for ${route.path}`);
    const html = mod.applyDocumentShell(shell, route.path, markup);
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
