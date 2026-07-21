import { listen } from "@tauri-apps/api/event";

type JarvisStatus = "idle" | "listening" | "processing" | "error";

const validStatuses: readonly JarvisStatus[] = ["idle", "listening", "processing", "error"];

function isValidStatus(status: unknown): status is JarvisStatus {
  return validStatuses.includes(status as JarvisStatus);
}

const pill = document.getElementById("jarvis-pill");

listen<JarvisStatus>("jarvis-status", (event) => {
  if (pill) {
    const status = isValidStatus(event.payload) ? event.payload : "idle";
    if (!isValidStatus(event.payload)) {
      console.warn(`Unexpected jarvis-status value: ${event.payload}`);
    }
    pill.setAttribute("data-status", status);
  }
});
