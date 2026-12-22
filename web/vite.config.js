import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  base: './',
  server: {
    fs: {
      // The page renders the repository README at build time.
      allow: ['..'],
    },
  },
})
