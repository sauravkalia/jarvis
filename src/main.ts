import { listen } from "@tauri-apps/api/event";

type JarvisStatus = "idle" | "listening" | "processing" | "error";

const pill = document.getElementById("jarvis-pill");

listen<JarvisStatus>("jarvis-status", (event) => {
  if (pill) {
    pill.setAttribute("data-status", event.payload);
  }
});
