import {invoke} from '../../lib/nativeInvoke';
import {listenLiveEvents} from '../../lib/ipc';
import {SetPreview as SharedPreview, type PreviewBridge, type PreviewProps} from '../../../shared/presentation/SetPreview';

const bridge: PreviewBridge = {
  resolveMedia: id => invoke<string>('set_media_resolve', {id}),
  listenSound: async send => {
    const {listen} = await import('@tauri-apps/api/event');
    return listen('soundboard-trigger', event => send(event.payload));
  },
  listenFrames: send => listenLiveEvents(event => {
    if (event.type === 'guest_thumbs') send(event.thumbs);
  }),
  setSources: (lease, ids) => invoke<void>('live_set_preview_sources', {lease, ids}),
};
export function SetPreview(props: Omit<PreviewProps, 'bridge'>) {
  return <SharedPreview {...props} bridge={bridge} />;
}
