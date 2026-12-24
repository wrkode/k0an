// k0an's browser tests: Gherkin features (playwright-bdd), as Prism's e2e is
// written, against a k0an container that lab/scripts/e2e-web.sh starts on the
// lab with the scripted test model (lab/scripted-llm): no model credential.
import { defineConfig, devices } from '@playwright/test';
import { defineBddConfig } from 'playwright-bdd';

const testDir = defineBddConfig({ features: 'features/*.feature', steps: 'steps/*.ts' });

export default defineConfig({
  testDir,
  // Scenarios share one k0an and one lab: one at a time.
  workers: 1,
  fullyParallel: false,
  retries: 0,
  timeout: 240_000,
  expect: { timeout: 30_000 },
  reporter: [['list'], ['html', { open: 'never' }]],
  use: {
    baseURL: process.env.K0AN_URL ?? 'http://127.0.0.1:3043',
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
});
