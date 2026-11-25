import { NextRequest, NextResponse } from "next/server";

const backend = process.env.RELAYFORGE_API_URL ?? "http://127.0.0.1:3000";

async function proxy(request: NextRequest, context: { params: Promise<{ path: string[] }> }) {
  const { path } = await context.params;
  const target = new URL(`/api/v1/${path.join("/")}`, backend);
  target.search = request.nextUrl.search;
  const headers = new Headers(request.headers);
  headers.delete("host"); headers.delete("content-length");
  const response = await fetch(target, {
    method: request.method,
    headers,
    body: ["GET", "HEAD"].includes(request.method) ? undefined : await request.arrayBuffer(),
    redirect: "manual",
    cache: "no-store",
  });
  const outgoing = new NextResponse(response.body, { status: response.status, headers: response.headers });
  outgoing.headers.delete("content-encoding");
  outgoing.headers.delete("content-length");
  return outgoing;
}

export { proxy as GET, proxy as POST, proxy as PUT, proxy as DELETE };
