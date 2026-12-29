import { test, expect } from "@playwright/test";
import { useTestServer } from "./support";

test.describe.configure({ timeout: 180_000 });

const app = useTestServer();

test.describe("Tablet PWA Configuration", () => {
  test("manifest.json returns valid PWA manifest", async ({ request }) => {
    // Wait for server readiness
    await expect(async () => {
      const response = await request.get(
        new URL("/healthz", app.baseURL).toString(),
        { timeout: 120_000 },
      );
      expect(response.ok()).toBeTruthy();
    }).toPass({ timeout: 180_000 });

    // Fetch manifest
    const response = await request.get(
      new URL("/ui/tablet/manifest.json", app.baseURL).toString(),
      { timeout: 30_000 },
    );
    expect(response.ok()).toBeTruthy();
    expect(response.headers()["content-type"]).toContain(
      "application/manifest+json",
    );

    const manifest = await response.json();

    // Verify required manifest fields
    expect(manifest.name).toBe("Bible Tablet");
    expect(manifest.short_name).toBe("Bible");
    expect(manifest.start_url).toBe("/ui/tablet");
    expect(manifest.display).toBe("standalone");
    expect(manifest.background_color).toBe("#08101f");
    expect(manifest.theme_color).toBe("#0e1726");

    // Verify Android PWA installability fields
    expect(manifest.id).toBe("/ui/tablet");
    expect(manifest.scope).toBe("/ui/tablet");

    // Verify icons array
    expect(manifest.icons).toHaveLength(2);
    expect(manifest.icons[0]).toMatchObject({
      src: "/ui/tablet/icon-192.png",
      sizes: "192x192",
      type: "image/png",
    });
    expect(manifest.icons[1]).toMatchObject({
      src: "/ui/tablet/icon-512.png",
      sizes: "512x512",
      type: "image/png",
    });
  });

  test("icon-192.png returns valid PNG", async ({ request }) => {
    const response = await request.get(
      new URL("/ui/tablet/icon-192.png", app.baseURL).toString(),
      { timeout: 30_000 },
    );
    expect(response.ok()).toBeTruthy();
    expect(response.headers()["content-type"]).toBe("image/png");

    const body = await response.body();
    // PNG magic bytes
    expect(body[0]).toBe(0x89);
    expect(body[1]).toBe(0x50); // P
    expect(body[2]).toBe(0x4e); // N
    expect(body[3]).toBe(0x47); // G
  });

  test("icon-512.png returns valid PNG", async ({ request }) => {
    const response = await request.get(
      new URL("/ui/tablet/icon-512.png", app.baseURL).toString(),
      { timeout: 30_000 },
    );
    expect(response.ok()).toBeTruthy();
    expect(response.headers()["content-type"]).toBe("image/png");

    const body = await response.body();
    // PNG magic bytes
    expect(body[0]).toBe(0x89);
    expect(body[1]).toBe(0x50);
    expect(body[2]).toBe(0x4e);
    expect(body[3]).toBe(0x47);
  });

  test("apple-touch-icon.png returns valid PNG", async ({ request }) => {
    const response = await request.get(
      new URL("/ui/tablet/apple-touch-icon.png", app.baseURL).toString(),
      { timeout: 30_000 },
    );
    expect(response.ok()).toBeTruthy();
    expect(response.headers()["content-type"]).toBe("image/png");

    const body = await response.body();
    // PNG magic bytes
    expect(body[0]).toBe(0x89);
    expect(body[1]).toBe(0x50);
    expect(body[2]).toBe(0x4e);
    expect(body[3]).toBe(0x47);
  });

  test("service worker returns valid JavaScript", async ({ request }) => {
    const response = await request.get(
      new URL("/ui/tablet/sw.js", app.baseURL).toString(),
      { timeout: 30_000 },
    );
    expect(response.ok()).toBeTruthy();
    expect(response.headers()["content-type"]).toContain("javascript");

    const body = await response.text();
    expect(body).toContain("Service Worker");
    expect(body).toContain("addEventListener");
    expect(body).toContain("skipWaiting");
  });

  test("tablet page has PWA meta tags", async ({ page, request }) => {
    // Wait for server readiness
    await expect(async () => {
      const response = await request.get(
        new URL("/healthz", app.baseURL).toString(),
        { timeout: 120_000 },
      );
      expect(response.ok()).toBeTruthy();
    }).toPass({ timeout: 180_000 });

    await page.goto(new URL("/ui/tablet", app.baseURL).toString());
    // Wait for WASM ready since PWA meta tags are injected dynamically
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });

    // Verify PWA manifest link
    const manifestLink = page.locator('link[rel="manifest"]');
    await expect(manifestLink).toHaveAttribute(
      "href",
      "/ui/tablet/manifest.json",
    );

    // Verify iOS meta tags
    const appleWebAppCapable = page.locator(
      'meta[name="apple-mobile-web-app-capable"]',
    );
    await expect(appleWebAppCapable).toHaveAttribute("content", "yes");

    const appleStatusBar = page.locator(
      'meta[name="apple-mobile-web-app-status-bar-style"]',
    );
    await expect(appleStatusBar).toHaveAttribute(
      "content",
      "black-translucent",
    );

    const appleTitle = page.locator('meta[name="apple-mobile-web-app-title"]');
    await expect(appleTitle).toHaveAttribute("content", "Bible Tablet");

    const appleTouchIcon = page.locator('link[rel="apple-touch-icon"]');
    await expect(appleTouchIcon).toHaveAttribute(
      "href",
      "/ui/tablet/apple-touch-icon.png",
    );

    // Verify Android meta tags
    const mobileWebAppCapable = page.locator(
      'meta[name="mobile-web-app-capable"]',
    );
    await expect(mobileWebAppCapable).toHaveAttribute("content", "yes");

    const themeColor = page.locator('meta[name="theme-color"]');
    await expect(themeColor).toHaveAttribute("content", "#0e1726");

    // Verify viewport includes PWA-specific settings
    const viewport = page.locator('meta[name="viewport"]');
    const viewportContent = await viewport.getAttribute("content");
    expect(viewportContent).toContain("viewport-fit=cover");
    expect(viewportContent).toContain("user-scalable=no");
  });

  test("slides have proper spacing (no overlap)", async ({ page, request }) => {
    // Wait for server readiness
    await expect(async () => {
      const response = await request.get(
        new URL("/healthz", app.baseURL).toString(),
        { timeout: 120_000 },
      );
      expect(response.ok()).toBeTruthy();
    }).toPass({ timeout: 180_000 });

    await page.goto(new URL("/ui/tablet", app.baseURL).toString());
    await page.waitForSelector('body[data-wasm-ready="true"]', {
      timeout: 30_000,
    });

    // Wait for presentation list to be visible
    await page
      .waitForSelector('[data-role="presentation-list"]', {
        state: "visible",
        timeout: 10_000,
      })
      .catch(() => {});

    // Check if any presentations exist
    const presentationCount = await page
      .locator('[data-role="presentation-button"]')
      .count();

    if (presentationCount === 0) {
      // No Bible presentations in test DB - verify CSS properties directly
      const slidesContainer = page.locator('[data-role="slides"]');
      const display = await slidesContainer.evaluate((el) => {
        return window.getComputedStyle(el).display;
      });
      // Verify block layout (not flex) for older Safari compatibility
      expect(display).toBe("block");
      return;
    }

    // Click first presentation to load slides
    const firstPresentation = page
      .locator('[data-role="presentation-button"]')
      .first();
    await firstPresentation.click();

    // Wait for slides to load
    const slides = page.locator(".tablet-slide");
    await expect(slides.first()).toBeVisible({ timeout: 10_000 });

    // Verify slides have gaps between them (margin-bottom creates spacing)
    const slideCount = await slides.count();
    if (slideCount >= 2) {
      const gaps = await page.evaluate(() => {
        const slideElements = document.querySelectorAll(".tablet-slide");
        const gaps: number[] = [];
        for (let i = 0; i < slideElements.length - 1; i++) {
          const rect1 = slideElements[i].getBoundingClientRect();
          const rect2 = slideElements[i + 1].getBoundingClientRect();
          gaps.push(rect2.top - rect1.bottom);
        }
        return gaps;
      });

      // 14 px and the clear edges of both, so 20 px between what is seen.
      for (const gap of gaps) {
        expect(gap).toBeGreaterThanOrEqual(14);
      }
    }
  });

  test("the bar stays over the verses while they are scrolled", async ({ page, request }) => {
    const created = await request.post(new URL("/bible/presentations", app.baseURL).toString(), {
      data: { name: `Dlhá ${Date.now()}` },
    });
    const { id } = (await created.json()) as { id: string };
    const slides = Array.from({ length: 30 }, (_, n) => ({
      bibleMain: `Verš ${n + 1}`,
      bibleTranslation: "",
      bibleMainReference: `Skúška 1:${n + 1}`,
    }));
    const added = await request.post(
      new URL(`/bible/presentations/${id}/append`, app.baseURL).toString(),
      { data: { slides } },
    );
    expect(added.ok()).toBeTruthy();

    await page.goto(new URL("/ui/tablet", app.baseURL).toString());
    await page.locator(`[data-role="presentation-button"][data-presentation-id="${id}"]`).click();
    const last = page.locator('[data-role="tablet-slide"]').last();
    await expect(last).toContainText("Verš 30");
    await expect(last).not.toBeInViewport();
    const bar = page.locator('[data-role="timer-bar"]');
    const place = await bar.boundingBox();
    await last.scrollIntoViewIfNeeded();
    await expect(last).toBeInViewport();
    expect(await bar.boundingBox()).toEqual(place);
    await expect(page.locator('[data-role="clear-bible"]')).toBeInViewport();
  });
});
