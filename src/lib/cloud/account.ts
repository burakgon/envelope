// The person's Envelope account over the server's routes (crates/envelope-accounts/ROUTES.md).
// How requests reach the server, and what only a browser or only the desktop app can do, is the
// shell's (`CloudShell`).

import type { CloudApi } from '../api';
import type { Agent, AgentEntry, CloudDevice, CloudIdentity, CloudInvite, CloudSession, Passkey, SignInMethods } from '../api/types';

export type Request = <T>(path: string, options?: { method?: string; body?: unknown }) => Promise<T>;

/** What a shell adds: windows, what the device can do, and leaving. */
export type CloudShell = Pick<CloudApi, 'known' | 'signOut' | 'connect' | 'returned' | 'addSignIn' | 'online' | 'onOnline' | 'waiting' | 'onWaiting' | 'addPasskey' | 'canAddPasskey' | 'inBrowser' | 'agentsUrl' | 'push'> & {
  request: Request;
  /**
   * Runs what ends the account and, once that is done, leaves nothing of it on this device. That the
   * session ends meanwhile is no news.
   */
  leaving(work: () => Promise<void>): Promise<void>;
};

export function createCloudApi({ request, leaving, ...shell }: CloudShell): CloudApi {
  const change = (method: string, path: string, body?: unknown) => request<void>(path, { method, body });
  return {
    ...shell,
    session: () => sessionOf(request),
    methods: () => request<SignInMethods>('/api/session/methods'),
    rename: (name) => change('PATCH', '/api/account', { name }),
    removeAccount: (confirm) => leaving(() => change('DELETE', '/api/account', { confirm })),
    invites: () => request<CloudInvite[]>('/api/invites'),
    invite: () => request('/api/invites', { method: 'POST', body: {} }),
    takeBack: (id) => change('DELETE', `/api/invites/${encodeURIComponent(id)}`),
    devices: () => request<CloudDevice[]>('/api/devices'),
    signOutDevice: (id) => change('DELETE', `/api/devices/${encodeURIComponent(id)}`),
    passkeys: () => request<Passkey[]>('/api/passkeys'),
    renamePasskey: (id, name) => change('PATCH', `/api/passkeys/${encodeURIComponent(id)}`, { name }),
    removePasskey: (id) => change('DELETE', `/api/passkeys/${encodeURIComponent(id)}`),
    newRecoveryCode: async () => (await request<{ code: string }>('/api/recovery', { method: 'POST', body: {} })).code,
    signIns: () => request<CloudIdentity[]>('/api/identities'),
    removeSignIn: (id) => change('DELETE', `/api/identities/${encodeURIComponent(id)}`),
    agents: () => request<Agent[]>('/api/agents'),
    removeAgent: (id) => change('DELETE', `/api/agents/${encodeURIComponent(id)}`),
    agentLog: (agent, limit) => request<AgentEntry[]>(`/api/agents/log?limit=${limit}${agent ? `&agent=${encodeURIComponent(agent)}` : ''}`),
    createToken: (input) => request('/api/agents/tokens', { method: 'POST', body: input }),
  };
}

/** Who is signed in; null for nobody. */
export async function sessionOf(request: Request): Promise<CloudSession | null> {
  try {
    return await request<CloudSession>('/api/session');
  } catch (e) {
    if ((e as { kind?: string })?.kind === 'signedOut') return null;
    throw e;
  }
}
