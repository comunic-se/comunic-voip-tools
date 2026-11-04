import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Porta fixa: o Tauri abre http://localhost:1420 em modo dev.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // fs.allow: os tokens de design ficam em ../assets/brand (fonte única para app e docs).
  server: { port: 1420, strictPort: true, fs: { allow: [".."] } },
  build: { target: "es2022" },
});
