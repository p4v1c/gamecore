/** The backend's HTTP verbs, shared by every `api/` group. */
export const BASE = '/api'

/** The error is the sentence of the backend: "503 Service Unavailable" means nothing on a TV. */
async function answer<T>(r: Response): Promise<T> {
  if (r.ok) return r.json()
  const payload = await r.json().catch(() => null)
  throw new Error(payload?.detail || `${r.status} ${r.statusText}`)
}

export async function get<T>(path: string): Promise<T> {
  return answer(await fetch(BASE + path))
}

export async function send<T>(method: string, path: string, body?: unknown): Promise<T> {
  return answer(await fetch(BASE + path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  }))
}

export const put = <T>(path: string, body?: unknown): Promise<T> => send('PUT', path, body)
export const post = <T>(path: string, body?: unknown): Promise<T> => send('POST', path, body)

export async function del<T>(path: string): Promise<T> {
  return answer(await fetch(BASE + path, { method: 'DELETE' }))
}
