# RelayForge dashboard

The dashboard is the operator-facing Next.js application for RelayForge. It consumes real authenticated API data through a same-origin server proxy; the only simulated screen is `/demo`, which is visibly labeled and performs no mutations.

## Development

Start the API first, then run:

```powershell
npm install
npm run dev
```

Open `http://127.0.0.1:3001`. Set `RELAYFORGE_API_URL` only when the API does not use its default `http://127.0.0.1:3000` address.

## Quality gates

```powershell
npm run typecheck
npm run lint
npm run build
```

Authentication uses the API's HTTP-only session cookie and CSRF token flow. Workspace selection is sent as `X-Workspace-Id`; authorization, scope checks, and tenant isolation are always enforced server-side.
