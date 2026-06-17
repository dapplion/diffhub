import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// Proxy /api to the Rust backend so the SPA can use same-origin requests.
const BACKEND = process.env.DIFFHUB_BACKEND ?? 'http://127.0.0.1:8787'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      '/api': { target: BACKEND, changeOrigin: true },
    },
  },
})
