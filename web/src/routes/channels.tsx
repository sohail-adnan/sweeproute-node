// Channels screen registration (story N7). The shell loads
// every registration in this folder through routes/index.ts;
// adding a screen is adding a file here, never editing the
// router.
import { defineRegistration } from './types';

export const registration = defineRegistration('channels', '/channels', 'shell', () => import('../pages/channels-page'), 'ChannelsPage');
