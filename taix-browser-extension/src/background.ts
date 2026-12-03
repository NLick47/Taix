import { browser } from './browser';
import { Tracker } from './core/tracker';

const tracker = new Tracker(browser);

const ready = tracker.start().catch((e) => {
  console.error('[Taix] tracker.start() 失败:', e);
});

browser.alarms.onAlarm.addListener((alarm) => {
  void ready.then(() => tracker.handleAlarm(alarm.name));
});
