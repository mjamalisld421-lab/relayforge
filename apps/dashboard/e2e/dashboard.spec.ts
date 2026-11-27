import { expect, Page, test } from "@playwright/test";

const workspace = { id: "00000000-0000-0000-0000-000000000099", name: "Acme", slug: "acme", role: "OWNER" };
const jobs = [
  { id: "01900000-0000-7000-8000-000000000001", workspace_id: workspace.id, job_type: "report.generate", queue_name: "reports", payload: { values: [1, 2] }, priority: 0, scheduled_at: "2026-01-01T00:00:00Z", status: "SUCCEEDED", attempt_count: 1, max_attempts: 3, result: { total: 3 }, created_at: "2026-01-01T00:00:00Z" },
  { id: "01900000-0000-7000-8000-000000000002", workspace_id: workspace.id, job_type: "data.transform", queue_name: "data", payload: { records: [] }, priority: 2, scheduled_at: "2026-01-02T00:00:00Z", status: "DEAD_LETTER", attempt_count: 3, max_attempts: 3, error_message: "synthetic failure", created_at: "2026-01-02T00:00:00Z" },
];

async function mockApi(page: Page) {
  await page.route("**/api/relay/**", async (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.replace("/api/relay/", "");
    const json = (body: unknown, status = 200) => route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
    if (path === "auth/login") return json({ csrf_token: "csrf-test", workspaces: [workspace], user: { display_name: "Ada" } });
    if (path === "auth/me") return json([workspace]);
    if (path === "overview") return json({ total_jobs: 2, queued_jobs: 0, running_jobs: 0, succeeded_jobs: 1, dead_letter_jobs: 1, cancelled_jobs: 0, retry_scheduled_jobs: 0, retry_attempts: 2, webhook_delivered: 4, webhook_failed: 1, average_execution_ms: 12.5 });
    if (path.startsWith("jobs?") || path === "jobs") return json({ items: jobs });
    if (path.endsWith("/attempts")) return json([{ attempt_number: 1, status: "SUCCEEDED", started_at: "2026-01-01T00:00:00Z" }]);
    if (path.endsWith("/retry") || path.endsWith("/cancel")) return json({});
    if (path === "workers") return json([{ worker_id: "worker-a", queues: ["reports"], concurrency: 4, active_jobs: 1, last_heartbeat_at: "2026-01-02T00:00:00Z", active: true }]);
    if (path === "webhook-endpoints") return json([]);
    if (path.startsWith("webhook-deliveries")) return json([]);
    if (path === "api-keys" || path === "workspace/members") return json([]);
    return json({ error: { message: `Unhandled mock ${path}` } }, 404);
  });
}

async function signIn(page: Page) {
  await mockApi(page);
  await page.goto("/login");
  await page.waitForLoadState("networkidle");
  await page.getByLabel("Email").fill("ada@example.test");
  await page.getByLabel("Password").fill("correct horse battery staple");
  await page.getByRole("button", { name: "Sign in securely" }).click();
  await expect(page).toHaveURL(/\/dashboard$/);
  await expect(page.getByText("Total jobs")).toBeVisible();
}

test("landing and labeled demo remain responsive", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: /Durable work/ })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.goto("/demo");
  await expect(page.getByText("Browser-only simulation")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test("authentication error is accessible", async ({ page }) => {
  await page.route("**/api/relay/auth/login", (route) => route.fulfill({ status: 401, contentType: "application/json", body: JSON.stringify({ error: { message: "Invalid email or password" } }) }));
  await page.goto("/login");
  await page.waitForLoadState("networkidle");
  await page.getByLabel("Email").fill("wrong@example.test");
  await page.getByLabel("Password").fill("wrong password");
  await page.getByRole("button", { name: "Sign in securely" }).click();
  await expect(page.getByText("Invalid email or password", { exact: true })).toBeVisible();
});

test("public registration validates and enters onboarding", async ({ page }) => {
  await page.route("**/api/relay/auth/register", (route) => route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ csrf_token: "csrf-register", workspaces: [workspace], user: { display_name: "Grace" } }) }));
  await page.goto("/register");
  await page.getByLabel("Full name").fill("Grace Hopper");
  await page.getByLabel("Email address").fill("grace@example.test");
  await page.getByLabel("Workspace name").fill("Compiler Lab");
  await page.getByLabel("Password", { exact: true }).fill("Secure-password-123");
  await page.getByLabel("Confirm password").fill("Secure-password-123");
  await page.getByRole("checkbox").check();
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page).toHaveURL(/\/onboarding$/);
  await expect(page.getByRole("heading", { name: "Run your first durable job." })).toBeVisible();
});

test("authenticated job filtering, details, and retry work", async ({ page, isMobile }) => {
  test.skip(Boolean(isMobile), "desktop workflow; mobile navigation is covered separately");
  await signIn(page);
  await page.getByRole("button", { name: "Jobs" }).click();
  await page.getByLabel("Filter by status").selectOption("DEAD_LETTER");
  await expect(page.getByText("data.transform")).toBeVisible();
  await expect(page.getByText("report.generate")).toBeHidden();
  await page.getByText("data.transform").click();
  await expect(page.getByRole("heading", { name: jobs[1].id })).toBeVisible();
  await expect(page.getByRole("button", { name: "Retry" })).toBeVisible();
});

test("mobile navigation exposes operational sections", async ({ page, isMobile }) => {
  test.skip(!isMobile, "mobile-only behavior");
  await signIn(page);
  await page.getByRole("button", { name: "Open navigation" }).click();
  await expect(page.getByRole("button", { name: "Webhooks" })).toBeVisible();
  await page.getByRole("button", { name: "Workers" }).click();
  await expect(page.getByRole("heading", { name: "Workers", level: 2, exact: true })).toBeVisible();
});
