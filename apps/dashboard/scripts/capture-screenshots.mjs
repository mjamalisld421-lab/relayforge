import { chromium } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";

const repo = path.resolve(process.cwd(), "../..");
const values = Object.fromEntries(fs.readFileSync(path.join(repo, ".env"), "utf8").split(/\r?\n/).filter(line => line && !line.startsWith("#") && line.includes("=")).map(line => { const at=line.indexOf("="); return [line.slice(0,at),line.slice(at+1)]; }));
const email=values.BOOTSTRAP_ADMIN_EMAIL, password=values.BOOTSTRAP_ADMIN_PASSWORD;
if(!email||!password) throw new Error("Ignored .env needs local bootstrap credentials.");
const output=path.join(repo,"docs","assets","screenshots"); fs.mkdirSync(output,{recursive:true});
const browser=await chromium.launch(); const page=await browser.newPage({viewport:{width:1440,height:1000},deviceScaleFactor:1});
try {
  await page.goto("http://127.0.0.1:3001/",{waitUntil:"networkidle"}); await page.screenshot({path:path.join(output,"landing.png"),fullPage:true});
  await page.goto("http://127.0.0.1:3001/demo",{waitUntil:"networkidle"}); await page.screenshot({path:path.join(output,"safe-demo.png"),fullPage:true});
  await page.goto("http://127.0.0.1:3001/login",{waitUntil:"networkidle"}); await page.getByLabel("Email").fill(email); await page.getByLabel("Password").fill(password); await page.getByRole("button",{name:"Sign in securely"}).click(); await page.waitForURL("**/dashboard"); await page.getByText("Total jobs").waitFor(); await page.screenshot({path:path.join(output,"dashboard-overview.png"),fullPage:true});
  await page.getByRole("button",{name:"Jobs"}).click(); await page.getByRole("heading",{name:"Jobs",level:2}).waitFor(); await page.screenshot({path:path.join(output,"dashboard-jobs.png")});
} finally { await browser.close(); }
console.log(`Captured genuine local screenshots in ${output}`);
