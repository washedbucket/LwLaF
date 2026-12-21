// LwLaF for Svelte apps: stores over window.lwlaf.

import { readable, writable } from "svelte/store";

export function invoke(command, args) {
  const store = writable({ result: undefined, error: undefined, loading: true });
  globalThis.lwlaf.invoke(command, args).then(
    (result) => store.set({ result, error: undefined, loading: false }),
    (error) => store.set({ result: undefined, error, loading: false }),
  );
  return store;
}

export function event(name, initial) {
  return readable(initial, (set) => globalThis.lwlaf.listen(name, (e) => set(e.payload)));
}
