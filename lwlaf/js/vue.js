// LwLaF for Vue apps: composables over window.lwlaf.

import { onMounted, onUnmounted, ref } from "vue";

export function useInvoke(command, args) {
  const result = ref(), error = ref(), loading = ref(false);
  const run = async (callArgs = args) => {
    loading.value = true;
    try { result.value = await globalThis.lwlaf.invoke(command, callArgs); error.value = undefined; }
    catch (e) { error.value = e; }
    finally { loading.value = false; }
    return result.value;
  };
  if (args !== undefined) onMounted(() => run(args));
  return { result, error, loading, run };
}

export function useEvent(name, initial) {
  const value = ref(initial);
  let off;
  onMounted(() => (off = globalThis.lwlaf.listen(name, (e) => (value.value = e.payload))));
  onUnmounted(() => off?.());
  return value;
}
