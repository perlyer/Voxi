import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

import {
  deleteStorageItems,
  downloadModel,
  downloadSherpaEngine,
  getState,
  getStorageUsage,
  reTranscribe,
  startRecording,
  subscribeState,
} from "./api";

describe("api IPC wrapper", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockReset();
  });

  it("calls expected Tauri commands", async () => {
    invokeMock.mockResolvedValue({});
    await getState();
    await startRecording();
    await reTranscribe("rec-1");
    await downloadModel("small");
    await downloadSherpaEngine();
    await getStorageUsage();
    await deleteStorageItems(["model:small"]);

    expect(invokeMock).toHaveBeenNthCalledWith(1, "get_state");
    expect(invokeMock).toHaveBeenNthCalledWith(2, "start_recording");
    expect(invokeMock).toHaveBeenNthCalledWith(3, "re_transcribe", {
      conversationId: "rec-1",
    });
    expect(invokeMock).toHaveBeenNthCalledWith(4, "download_model", {
      modelId: "small",
    });
    expect(invokeMock).toHaveBeenNthCalledWith(5, "download_sherpa_engine");
    expect(invokeMock).toHaveBeenNthCalledWith(6, "get_storage_usage");
    expect(invokeMock).toHaveBeenNthCalledWith(7, "delete_storage_items", {
      itemIds: ["model:small"],
    });
  });

  it("subscribes to voxi://state", async () => {
    listenMock.mockResolvedValue(() => {});
    const handler = vi.fn();
    await subscribeState(handler);
    expect(listenMock).toHaveBeenCalledWith("voxi://state", expect.any(Function));
  });
});
