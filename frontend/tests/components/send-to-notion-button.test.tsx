import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestInstance, type ReactTestRenderer } from 'react-test-renderer';
import type { NotionDelivery, NotionDeliveryEvent, NotionSettings } from '../../src/lib/notion';
import { recordToasts } from '../fixtures/toast';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalEvent = { ...await import('@tauri-apps/api/event') };
afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/api/event', () => originalEvent);
});

type ToastOptions = { action?: { label: string; onClick: () => void } } | undefined;
let toast: Awaited<ReturnType<typeof recordToasts>>;

const PAGE_URL = 'https://app.notion.com/p/page-1';
let connected = true;
let sendError: string | null = null;
let delivery: NotionDelivery;
const invoke = mock(async (command: string, _args?: Record<string, unknown>): Promise<unknown> => {
  if (command === 'get_notion_settings') {
    const settings: NotionSettings = {
      connected, parent_kind: connected ? 'data_source' : null, parent_name: 'Meetings', target: '',
      send_on_summary: true, include_transcript: true,
    };
    return settings;
  }
  if (command === 'send_meeting_to_notion') {
    if (sendError) throw sendError;
    return delivery;
  }
  if (command === 'open_external_url') return null;
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke }));

type Handler = (event: { payload: NotionDeliveryEvent }) => void;
let handlers: Handler[] = [];
let stopped = 0;
const listen = mock(async (_event: string, handler: Handler) => {
  handlers.push(handler);
  return () => {
    stopped += 1;
    handlers = handlers.filter((h) => h !== handler);
  };
});
mock.module('@tauri-apps/api/event', () => ({ ...originalEvent, listen }));
const { SendToNotionButton } = await import('../../src/components/MeetingDetails/SendToNotionButton');

let renderer: ReactTestRenderer | undefined;
async function settle() {
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
}
async function mount(props: { canSend?: boolean } = {}) {
  await act(async () => {
    renderer = create(<SendToNotionButton meetingId="meeting-1" canSend={props.canSend ?? true} hasUnsavedChanges={false} />);
  });
  await settle();
}
const buttons = () => renderer!.root.findAll((n) => n.type === 'button');
async function press(node: ReactTestInstance) {
  await act(async () => { await node.props.onClick(); });
  await settle();
}
async function emit(event: NotionDeliveryEvent) {
  await act(async () => { handlers.forEach((handler) => handler({ payload: event })); });
}
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command);

beforeEach(async () => {
  connected = true;
  sendError = null;
  delivery = { page_url: PAGE_URL, transcript_omitted: false };
  handlers = [];
  stopped = 0;
  invoke.mockClear();
  listen.mockClear();
  toast = await recordToasts();
});
afterEach(async () => {
  if (renderer) await act(async () => renderer!.unmount());
  renderer = undefined;
  toast.restore();
});

describe('Send to Notion button', () => {
  test('is absent, and listens for nothing, until Notion is connected', async () => {
    connected = false;
    await mount();
    expect(buttons()).toHaveLength(0);
    expect(listen).not.toHaveBeenCalled();
  });

  test('creates the page and offers to open it', async () => {
    await mount();
    await press(buttons()[0]);

    expect(calls('send_meeting_to_notion')[0][1]).toEqual({ meetingId: 'meeting-1' });
    expect(toast.success).toHaveBeenCalledTimes(1);
    const [message, options] = toast.success.mock.calls[0] as [string, ToastOptions];
    expect(message).toBe('Meeting sent to Notion');
    expect(options?.action?.label).toBe('Open');

    await act(async () => { options!.action!.onClick(); });
    expect(calls('open_external_url')[0][1]).toEqual({ url: PAGE_URL });
  });

  test('offers no link when Notion returned none', async () => {
    delivery = { page_url: null, transcript_omitted: false };
    await mount();
    await press(buttons()[0]);

    expect(toast.success.mock.calls[0]).toEqual(['Meeting sent to Notion', undefined]);
  });

  test('warns when the page was created without the transcript', async () => {
    delivery = { page_url: PAGE_URL, transcript_omitted: true };
    await mount();
    await press(buttons()[0]);

    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.warning.mock.calls[0][0]).toBe('Sent to Notion without the transcript: Notion did not accept it');
  });

  test('shows why a send failed and can be pressed again', async () => {
    sendError = 'Notion rejected the token. Copy the integration secret again from notion.so/profile/integrations.';
    await mount();
    await press(buttons()[0]);

    expect(toast.error).toHaveBeenCalledWith(sendError);
    expect(toast.success).not.toHaveBeenCalled();
    expect(buttons()[0].props.disabled).toBe(false);
  });

  test('reports automatic deliveries for this meeting even while the button is hidden', async () => {
    await mount({ canSend: false });
    expect(buttons()).toHaveLength(0);
    expect(listen.mock.calls[0][0]).toBe('notion-delivery');

    await emit({ meeting_id: 'meeting-1', automatic: true, ok: true, error: null, page_url: PAGE_URL, transcript_omitted: false });
    expect(toast.success.mock.calls[0][0]).toBe('Meeting sent to Notion');

    await emit({ meeting_id: 'meeting-1', automatic: true, ok: false, error: 'Could not connect to Notion. Check your internet connection.', page_url: null, transcript_omitted: false });
    expect(toast.error).toHaveBeenCalledWith('Notion: Could not connect to Notion. Check your internet connection.');
  });

  test('ignores deliveries of other meetings and its own manual sends', async () => {
    await mount();
    await emit({ meeting_id: 'meeting-2', automatic: true, ok: true, error: null, page_url: PAGE_URL, transcript_omitted: false });
    await emit({ meeting_id: 'meeting-1', automatic: false, ok: true, error: null, page_url: PAGE_URL, transcript_omitted: false });
    await emit({ meeting_id: 'meeting-1', automatic: false, ok: false, error: 'boom', page_url: null, transcript_omitted: false });

    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).not.toHaveBeenCalled();
  });

  test('stops listening when the meeting is closed', async () => {
    await mount();
    expect(handlers).toHaveLength(1);
    await act(async () => renderer!.unmount());
    renderer = undefined;

    expect(stopped).toBe(1);
    expect(handlers).toHaveLength(0);
  });
});
