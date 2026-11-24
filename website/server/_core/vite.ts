import express, { type Express } from "express";
import fs from "fs";
import { type Server } from "http";
import { nanoid } from "nanoid";
import path from "path";
import { createServer as createViteServer } from "vite";
import { isMacAlias } from "@shared/seo";
import viteConfig from "../../vite.config";

export async function setupVite(app: Express, server: Server) {
  const serverOptions = {
    middlewareMode: true,
    hmr: { server },
    allowedHosts: true as const,
  };

  const vite = await createViteServer({
    ...viteConfig,
    configFile: false,
    // Keep the file-serving limits of vite.config.ts; only the options above differ here.
    server: { ...viteConfig.server, ...serverOptions },
    appType: "custom",
  });

  app.use(vite.middlewares);
  app.use("*", async (req, res, next) => {
    const url = req.originalUrl;

    try {
      const clientTemplate = path.resolve(
        import.meta.dirname,
        "../..",
        "client",
        "index.html"
      );

      // always reload the index.html file from disk incase it changes
      let template = await fs.promises.readFile(clientTemplate, "utf-8");
      template = template.replace(
        `src="/src/main.tsx"`,
        `src="/src/main.tsx?v=${nanoid()}"`
      );
      const page = await vite.transformIndexHtml(url, template);
      res.status(200).set({ "Content-Type": "text/html" }).end(page);
    } catch (e) {
      vite.ssrFixStacktrace(e as Error);
      next(e);
    }
  });
}

function defaultDistPath(): string {
  return process.env.NODE_ENV === "development"
    ? path.resolve(import.meta.dirname, "../..", "dist", "public")
    : path.resolve(import.meta.dirname, "public");
}

function resolvePrerendered(distPath: string, pathname: string): string | null {
  let decoded = pathname;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    return null;
  }
  if (
    decoded.includes("\0") ||
    decoded.includes("\\") ||
    decoded.split("/").some(seg => seg === "..")
  ) {
    return null;
  }
  const normalized = decoded.length > 1 ? decoded.replace(/\/+$/, "") : decoded;
  const rels =
    normalized === "/"
      ? ["index.html"]
      : [
          `${normalized.slice(1)}.html`,
          path.join(normalized.slice(1), "index.html"),
        ];
  const root = path.resolve(distPath);
  for (const rel of rels) {
    const full = path.resolve(root, rel);
    if (full !== root && !full.startsWith(root + path.sep)) continue;
    if (fs.existsSync(full) && fs.statSync(full).isFile()) return full;
  }
  return null;
}

export function serveStatic(app: Express, distPath = defaultDistPath()) {
  if (!fs.existsSync(distPath)) {
    console.error(
      `Could not find the build directory: ${distPath}, make sure to build the client first`
    );
  }

  app.use((req, res, next) => {
    if (isMacAlias(req.path || "/")) {
      const search = req.url.includes("?")
        ? req.url.slice(req.url.indexOf("?"))
        : "";
      res.redirect(301, `/antidetect-browser-for-mac${search}`);
      return;
    }
    next();
  });

  app.use((req, res, next) => {
    const base = path.posix.basename(req.path);
    if (base === "_headers" || base === "_redirects") {
      res.set("X-Robots-Tag", "noindex, nofollow");
      res.status(404).type("text/plain").send("Not Found");
      return;
    }
    next();
  });

  app.use(
    express.static(distPath, {
      index: false,
      redirect: false,
      setHeaders(res, filePath) {
        if (filePath.endsWith(`${path.sep}manifest.json`)) {
          res.setHeader("Content-Type", "application/manifest+json");
        }
      },
    })
  );

  // Prerendered routes keep their own HTML. Everything else is a real 404,
  // including the literal /404 template, so crawlers never see the homepage.
  // Mounted with no path: Express 4's "*" mount rewrites req.path to "/".
  app.use((req, res) => {
    const pathname = req.path || "/";
    const normalized =
      pathname.length > 1 ? pathname.replace(/\/+$/, "") : pathname;
    const hasExt = /\.[a-z0-9]+$/i.test(normalized);
    if (!hasExt && normalized !== "/404") {
      const file = resolvePrerendered(distPath, normalized);
      if (file) {
        res.status(200).sendFile(file);
        return;
      }
    }
    const notFound = path.resolve(distPath, "404.html");
    res.set("X-Robots-Tag", "noindex, nofollow");
    res.set("Cache-Control", "no-store");
    if (fs.existsSync(notFound)) {
      res.status(404).sendFile(notFound);
      return;
    }
    res.status(404).type("text/plain").send("Not Found");
  });
}
