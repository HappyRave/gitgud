import { describe, expect, it } from "vitest";
import { joinMessage, splitMessage } from "./commitText";

describe("splitMessage", () => {
  it("takes the first line as the summary and the rest as the body", () => {
    expect(splitMessage("Subject\n\nBody\n\nFixes #1")).toEqual({ summary: "Subject", gap: "\n\n", body: "Body\n\nFixes #1" });
    expect(splitMessage("Subject")).toEqual({ summary: "Subject", gap: "\n\n", body: "" });
    expect(splitMessage("")).toEqual({ summary: "", gap: "\n\n", body: "" });
  });

  it.each(["Subject\n\nBody", "one\ntwo", "\n\nno subject", "a\n\n\n b ", "plain"])("gives %j back when joined", (text) => {
    expect(joinMessage(splitMessage(text))).toBe(text);
  });

  it("reads Windows line ends as newlines", () => {
    expect(joinMessage(splitMessage("a\r\n\r\nb"))).toBe("a\n\nb");
  });
});
