import { spyOn } from 'bun:test';

type ToastMethod = 'success' | 'error' | 'warning' | 'info';
type Recorder = ReturnType<typeof spyOn>;

/**
 * Records the toasts the app code shows, without displaying them.
 *
 * Module mocks are shared by every test file, so replacing 'sonner' with `mock.module` is only
 * reliable until another file replaces or restores it. This spies on whichever `toast` object the
 * app code sees at this moment instead; call it in `beforeEach` and `restore()` in `afterEach`.
 */
export async function recordToasts(): Promise<Record<ToastMethod, Recorder> & { restore: () => void }> {
  const { toast } = (await import('sonner')) as unknown as { toast: Record<ToastMethod, (...args: unknown[]) => unknown> };
  const record = (method: ToastMethod) => {
    // Another file's stand-in may not define every method.
    if (typeof toast[method] !== 'function') toast[method] = () => undefined;
    return spyOn(toast, method).mockImplementation(() => undefined);
  };
  const recorders = { success: record('success'), error: record('error'), warning: record('warning'), info: record('info') };
  return { ...recorders, restore: () => Object.values(recorders).forEach((recorder) => recorder.mockRestore()) };
}
