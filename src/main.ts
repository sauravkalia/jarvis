import { listen } from "@tauri-apps/api/event";

type JarvisStatus =
  | "idle"
  | "sleeping"
  | "listening"
  | "processing"
  | "working"
  | "speaking"
  | "notification"
  | "error";

// ── SVG mapping per state ──
const STATE_SVGS: Record<JarvisStatus, string> = {
  idle: "/ironman-idle-follow.svg",
  sleeping: "/ironman-sleeping.svg",
  listening: "/ironman-working-thinking.svg",
  processing: "/ironman-working-typing.svg",
  working: "/ironman-working-building.svg", // overridden by the working cycle
  speaking: "/ironman-happy.svg",
  notification: "/ironman-notification.svg",
  error: "/ironman-error.svg",
};

// While "working", cycle through the activity sprites for a lively busy loop.
const WORKING_FRAMES = [
  "/ironman-working-building.svg",
  "/ironman-working-carrying.svg",
  "/ironman-working-conducting.svg",
  "/ironman-working-juggling.svg",
  "/ironman-working-sweeping.svg",
];
const WORKING_FRAME_MS = 1100;

const STATUS_LABELS: Record<JarvisStatus, string> = {
  idle: 'Say "Hey Jarvis"',
  sleeping: "Zzz…",
  listening: "Listening…",
  processing: "Thinking…",
  working: "On it…",
  speaking: "Speaking…",
  notification: "Done",
  error: "Connection lost",
};

// Eye tracking states use <object> (live DOM), others use <img> (playback only)
const EYE_TRACKING_STATES: JarvisStatus[] = ["idle"];

// Idle micro-behaviors before sleeping
const YAWN_AFTER_MS = 12_000;
const SLEEP_AFTER_MS = 30_000;
const YAWN_SPRITE = "/ironman-idle-yawn.svg";
const COLLAPSE_SPRITE = "/ironman-collapse-sleep.svg";

const BUBBLE_MAX_MS = 9_000; // safety auto-hide if no state change follows

// ── DOM elements ──
const petSvg = document.getElementById("pet-svg") as HTMLObjectElement;
const petImg = document.getElementById("pet-img") as HTMLImageElement;
const statusLabel = document.getElementById("status-label")!;
const speechBubble = document.getElementById("speech-bubble")!;

let currentStatus: JarvisStatus = "idle";
let eyeTrackingActive = true;

// ── Eye tracking ──
const EYE_MAX_OFFSET = 2;
const BODY_SCALE = 0.25;

function applyEyeTracking(e: MouseEvent) {
  if (!eyeTrackingActive) return;

  const svgDoc = petSvg.contentDocument;
  if (!svgDoc) return;

  const eyes = svgDoc.getElementById("eyes-js");
  const body = svgDoc.getElementById("body-js");
  const shadow = svgDoc.getElementById("shadow-js");

  if (!eyes) return;

  const rect = petSvg.getBoundingClientRect();
  const cx = rect.left + rect.width * 0.489;
  const cy = rect.top + rect.height * 0.2;

  const dx = (e.clientX - cx) / (window.innerWidth / 2);
  const dy = (e.clientY - cy) / (window.innerHeight / 2);

  const ex = Math.max(-EYE_MAX_OFFSET, Math.min(EYE_MAX_OFFSET, dx * EYE_MAX_OFFSET));
  const ey = Math.max(-EYE_MAX_OFFSET, Math.min(EYE_MAX_OFFSET, dy * EYE_MAX_OFFSET));

  eyes.style.transform = `translate(${ex}px, ${ey}px)`;

  if (body) {
    body.style.transform = `translate(${ex * BODY_SCALE}px, ${ey * BODY_SCALE}px)`;
  }

  if (shadow) {
    const stretch = 1 + Math.abs(ex) * 0.15;
    const shift = ex * 0.3;
    shadow.style.transform = `scaleX(${stretch}) translateX(${shift}px)`;
  }
}

function startEyeTracking() {
  stopEyeTracking();
  eyeTrackingActive = true;
  document.addEventListener("mousemove", applyEyeTracking);
}

function stopEyeTracking() {
  eyeTrackingActive = false;
  document.removeEventListener("mousemove", applyEyeTracking);
}

// ── Rendering helpers ──
function showObject(svgFile: string) {
  petSvg.style.display = "block";
  petImg.style.display = "none";
  if (petSvg.data !== svgFile) petSvg.data = svgFile;
}

function showImg(svgFile: string) {
  petSvg.style.display = "none";
  petImg.style.display = "block";
  petImg.src = svgFile;
}

// ── Working animation cycle ──
let workingTimer: ReturnType<typeof setInterval> | null = null;

function startWorkingAnim() {
  stopWorkingAnim();
  let i = 0;
  showImg(WORKING_FRAMES[0]);
  workingTimer = setInterval(() => {
    i = (i + 1) % WORKING_FRAMES.length;
    showImg(WORKING_FRAMES[i]);
  }, WORKING_FRAME_MS);
}

function stopWorkingAnim() {
  if (workingTimer) {
    clearInterval(workingTimer);
    workingTimer = null;
  }
}

// ── Idle → yawn → sleep behavior ──
let yawnTimer: ReturnType<typeof setTimeout> | null = null;
let sleepTimer: ReturnType<typeof setTimeout> | null = null;

function clearIdleBehaviors() {
  if (yawnTimer) { clearTimeout(yawnTimer); yawnTimer = null; }
  if (sleepTimer) { clearTimeout(sleepTimer); sleepTimer = null; }
}

function scheduleIdleBehaviors() {
  clearIdleBehaviors();
  yawnTimer = setTimeout(() => {
    if (currentStatus !== "idle") return;
    // brief yawn, then settle back to the tracking sprite
    showImg(YAWN_SPRITE);
    stopEyeTracking();
    setTimeout(() => {
      if (currentStatus === "idle") {
        showObject(STATE_SVGS.idle);
        startEyeTracking();
      }
    }, 1800);
  }, YAWN_AFTER_MS);

  sleepTimer = setTimeout(() => {
    if (currentStatus !== "idle") return;
    showImg(COLLAPSE_SPRITE);
    stopEyeTracking();
    setTimeout(() => {
      if (currentStatus === "idle") switchState("sleeping");
    }, 900);
  }, SLEEP_AFTER_MS);
}

// ── Speech bubble ──
let bubbleTimer: ReturnType<typeof setTimeout> | null = null;

function showBubble(text: string) {
  if (bubbleTimer) clearTimeout(bubbleTimer);
  speechBubble.textContent = text;
  speechBubble.classList.add("visible");
  bubbleTimer = setTimeout(hideBubble, BUBBLE_MAX_MS);
}

function hideBubble() {
  if (bubbleTimer) { clearTimeout(bubbleTimer); bubbleTimer = null; }
  speechBubble.classList.remove("visible");
}

// ── State switching ──
function switchState(status: JarvisStatus) {
  if (status === currentStatus) return;

  clearIdleBehaviors();
  stopWorkingAnim();
  if (status !== "speaking" && status !== "notification") hideBubble();

  const svgFile = STATE_SVGS[status];

  if (status === "working") {
    startWorkingAnim();
    stopEyeTracking();
  } else if (EYE_TRACKING_STATES.includes(status)) {
    showObject(svgFile);
    startEyeTracking();
  } else {
    showImg(svgFile);
    stopEyeTracking();
  }

  statusLabel.setAttribute("data-status", status);
  statusLabel.textContent = STATUS_LABELS[status] || status;
  currentStatus = status;

  if (status === "idle") scheduleIdleBehaviors();
}

// ── Double-click reaction ──
let clickCount = 0;
let clickTimer: ReturnType<typeof setTimeout> | null = null;

document.getElementById("pet-container")?.addEventListener("click", (e) => {
  e.preventDefault();
  clickCount++;

  if (clickTimer) clearTimeout(clickTimer);
  clickTimer = setTimeout(() => {
    if (clickCount >= 2) {
      const prevStatus = currentStatus;
      switchState("speaking");
      setTimeout(() => switchState(prevStatus === "speaking" ? "idle" : prevStatus), 2500);
    }
    clickCount = 0;
  }, 300);
});

// ── Initialize ──
switchState("idle");

// ── Listen for events from the Tauri backend ──
listen<string>("jarvis-status", (event) => {
  switchState(event.payload as JarvisStatus);
});

listen<string>("jarvis-speech", (event) => {
  showBubble(event.payload);
});
