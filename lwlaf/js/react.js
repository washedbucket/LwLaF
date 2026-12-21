// LwLaF for React apps: `useInvoke` and `useEvent` hooks over window.lwlaf (or the Tauri names it also answers to).

import { useCallback, useEffect, useState } from "react";

const bridge = () => globalThis.lwlaf ?? { invoke: globalThis.__TAURI__.core.invoke, listen: (e, cb) => { let off; globalThis.__TAURI__.event.listen(e, cb).then((f) => (off = f)); return () => off?.(); } };

export function useInvoke(command, args) {
  const [state, setState] = useState({ result: undefined, error: undefined, loading: args !== undefined });
  const key = JSON.stringify(args);
  const run = useCallback((callArgs = args) => {
    setState((s) => ({ ...s, loading: true }));
    return bridge().invoke(command, callArgs).then(
      (result) => (setState({ result, error: undefined, loading: false }), result),
      (error) => setState({ result: undefined, error, loading: false }),
    );
  }, [command, key]);
  useEffect(() => { if (args !== undefined) run(args); }, [run]);
  return { ...state, run };
}

export function useEvent(name, initial) {
  const [value, setValue] = useState(initial);
  useEffect(() => bridge().listen(name, (e) => setValue(e.payload)), [name]);
  return value;
}
