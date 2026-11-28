// Keeps the user's disc image in the browser's private storage (OPFS) so it only has to be
// chosen once per browser. Nothing leaves the machine. Every call is best-effort: where the
// storage API is missing or refuses, the pages simply ask for the image again next time.
const NAME = 'ecstatica.iso';

const dir = async () => {
  const s = navigator.storage as StorageManager | undefined;
  if (!s?.getDirectory) throw new Error('no private file storage');
  return s.getDirectory();
};

/** The remembered disc image, if any. */
export async function cachedIso(): Promise<File | undefined> {
  try {
    const f = await (await (await dir()).getFileHandle(NAME)).getFile();
    return f.size > 0 ? f : undefined;
  } catch { return undefined; }
}

/** Remember a disc image that loaded successfully. */
export async function rememberIso(data: Blob | Uint8Array): Promise<void> {
  try {
    const h = await (await dir()).getFileHandle(NAME, { create: true });
    const w = await h.createWritable();
    await w.write(data as Blob);
    await w.close();
    void navigator.storage.persist?.();
  } catch { /* not available here */ }
}

export async function forgetIso(): Promise<void> {
  try { await (await dir()).removeEntry(NAME); } catch { /* nothing stored */ }
}

/** Where the dev server (and a self-hosted copy) serves the image; relative so sub-path hosting works. */
export const ISO_URL = `${import.meta.env.BASE_URL}game/ecstatica.iso`;
export const CACHED_LABEL = 'saved disc image';
