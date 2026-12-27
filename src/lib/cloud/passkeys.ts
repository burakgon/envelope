// Passkeys (WebAuthn) as JSON: what the server sends and takes. Older browsers cannot translate it
// themselves.

import { t } from '../i18n';

type Json = Record<string, unknown>;

const bytes = (text: string): ArrayBuffer => {
  const raw = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(raw, (c) => c.charCodeAt(0)).buffer;
};
const text = (buffer: ArrayBuffer): string =>
  btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

const known = (list: unknown) => ((list as Json[] | undefined) ?? []).map((c) => ({ ...c, id: bytes(c.id as string) }) as unknown as PublicKeyCredentialDescriptor);

export const passkeysWork = () => typeof PublicKeyCredential === 'function' && !!navigator.credentials;

/** Whether a sign-in form can offer passkeys in its field (autofill). */
export const autofillWorks = async (): Promise<boolean> =>
  passkeysWork() && !!(await PublicKeyCredential.isConditionalMediationAvailable?.().catch(() => false));

/** Makes a passkey: the answer to `…/start`, and what `…/finish` takes. */
export async function makePasskey(options: { publicKey: Json }): Promise<unknown> {
  const o = options.publicKey;
  const publicKey =
    PublicKeyCredential.parseCreationOptionsFromJSON?.(o as unknown as PublicKeyCredentialCreationOptionsJSON) ??
    ({
      ...o,
      challenge: bytes(o.challenge as string),
      user: { ...(o.user as Json), id: bytes((o.user as Json).id as string) },
      excludeCredentials: known(o.excludeCredentials),
    } as unknown as PublicKeyCredentialCreationOptions);
  return asJson(await ask(() => navigator.credentials.create({ publicKey })));
}

/** Signs in with a passkey; `autofill`: offered in the form's field until `signal` ends it. */
export async function usePasskey(options: { publicKey: Json }, autofill = false, signal?: AbortSignal): Promise<unknown> {
  const o = options.publicKey;
  const publicKey =
    PublicKeyCredential.parseRequestOptionsFromJSON?.(o as unknown as PublicKeyCredentialRequestOptionsJSON) ??
    ({ ...o, challenge: bytes(o.challenge as string), allowCredentials: known(o.allowCredentials) } as unknown as PublicKeyCredentialRequestOptions);
  return asJson(await ask(() => navigator.credentials.get({ publicKey, signal, ...(autofill ? { mediation: 'conditional' as const } : {}) })));
}

async function ask(run: () => Promise<Credential | null>): Promise<PublicKeyCredential> {
  try {
    const credential = await run();
    if (credential) return credential as PublicKeyCredential;
  } catch (e) {
    const name = e instanceof DOMException ? e.name : '';
    // One kind for no, for a device without a passkey and for too late: browsers do not say which.
    if (name === 'NotAllowedError' || name === 'AbortError') throw { kind: 'cancelled', message: t('cloud.passkeyCancelled') };
    if (name === 'InvalidStateError') throw { kind: 'invalid', message: t('cloud.passkeyThere') };
    throw { kind: 'error', message: t('cloud.passkeyFailed') };
  }
  throw { kind: 'cancelled', message: t('cloud.passkeyCancelled') };
}

function asJson(c: PublicKeyCredential): unknown {
  if (typeof c.toJSON === 'function') return c.toJSON();
  const r = c.response as AuthenticatorAttestationResponse & AuthenticatorAssertionResponse;
  const response: Json = { clientDataJSON: text(r.clientDataJSON) };
  if (r.attestationObject) {
    response.attestationObject = text(r.attestationObject);
    response.transports = r.getTransports?.() ?? [];
  } else {
    response.authenticatorData = text(r.authenticatorData);
    response.signature = text(r.signature);
    if (r.userHandle) response.userHandle = text(r.userHandle);
  }
  return {
    id: c.id,
    rawId: text(c.rawId),
    type: c.type,
    response,
    authenticatorAttachment: c.authenticatorAttachment ?? undefined,
    clientExtensionResults: c.getClientExtensionResults(),
  };
}
