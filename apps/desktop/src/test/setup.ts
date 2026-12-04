import "@testing-library/jest-dom/vitest";

import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

if (typeof navigator !== "undefined" && navigator.userAgent.includes("jsdom")) {
  Object.defineProperty(HTMLCanvasElement.prototype, "getContext", {
    value: () => null,
    configurable: true,
  });
}

afterEach(() => {
  cleanup();
});
