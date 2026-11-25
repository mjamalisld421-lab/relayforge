export type Workspace = { id: string; name: string; slug: string; role: "OWNER"|"ADMIN"|"DEVELOPER"|"VIEWER" };
export type Job = { id:string; workspace_id:string; job_type:string; queue_name:string; payload:unknown; priority:number; scheduled_at:string; status:string; attempt_count:number; max_attempts:number; result?:unknown; error_message?:string; created_at:string };
export type Delivery = { id:string; status:string; attempt_count:number; last_status_code?:number; last_error?:string; created_at:string };
export type Endpoint = { id:string; name:string; url:string; enabled:boolean; event_types:string[]; secret_version:number };
export type Worker = { worker_id:string; queues:string[]; concurrency:number; active_jobs:number; last_heartbeat_at:string; active:boolean };
export type Metrics = { total_jobs:number;queued_jobs:number;running_jobs:number;succeeded_jobs:number;dead_letter_jobs:number;cancelled_jobs:number;retry_scheduled_jobs:number;retry_attempts:number;webhook_delivered:number;webhook_failed:number;average_execution_ms?:number };

export async function api<T>(path:string, options:RequestInit={}, workspace?:string):Promise<T>{
  const csrf=typeof window!=="undefined"?sessionStorage.getItem("relayforge_csrf"):null;
  const headers=new Headers(options.headers); if(options.body&&!headers.has("content-type"))headers.set("content-type","application/json");
  if(csrf)headers.set("x-csrf-token",csrf); if(workspace)headers.set("x-workspace-id",workspace);
  const response=await fetch(`/api/relay/${path}`,{...options,headers,cache:"no-store"});
  if(response.status===401&&typeof window!=="undefined"&&!location.pathname.startsWith("/login")){window.location.replace("/login");throw new Error("Session expired");}
  if(!response.ok){const body=await response.json().catch(()=>null);throw new Error(body?.error?.message??`Request failed (${response.status})`);}
  if(response.status===204)return undefined as T; return response.json() as Promise<T>;
}
