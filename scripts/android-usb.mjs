import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { createServer } from "vite";

const sdk = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT;
const adb = sdk ? join(sdk, "platform-tools", process.platform === "win32" ? "adb.exe" : "adb") : "adb";
const run = (...args) => execFileSync(adb, args, { encoding: "utf8" }).trim();
const serial = run("-d", "get-serialno");
const device = (...args) => run("-s", serial, ...args);
const app = "jp.hatsuboshi.funkotplayer.dev";
const port = "tcp:1420";

if (!device("shell", "pm", "path", app).startsWith("package:")) {
  throw new Error("Install the Funkot Dev APK on the USB device first.");
}

delete process.env.TAURI_DEV_HOST;
const server = await createServer({ server: { host: "127.0.0.1", port: 1420, strictPort: true } });
let connected = false;
try {
  await server.listen();
  device("reverse", "--no-rebind", port, port);
  connected = true;
  const result = device("shell", "am", "start", "-S", "-W", "-n", app + "/jp.hatsuboshi.funkotplayer.MainActivity");
  if (!result.includes("Status: ok")) throw new Error(result);
  console.log("Funkot Dev connected via USB. Press Enter to stop.");
  await new Promise((resolve) => {
    process.once("SIGINT", resolve);
    process.once("SIGTERM", resolve);
    if (process.stdin.isTTY) {
      process.stdin.setRawMode(true);
      process.stdin.on("data", (key) => {
        if (key.includes(3) || key.includes(13)) resolve();
      });
    }
  });
} finally {
  if (process.stdin.isTTY) {
    process.stdin.setRawMode(false);
    process.stdin.pause();
  }
  await server.close();
  if (connected) {
    try {
      device("shell", "am", "force-stop", app);
    } finally {
      device("reverse", "--remove", port);
    }
  }
}
