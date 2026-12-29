const REPO = "vyumedia/vyu-dev";

export const ISSUE_URL = `https://github.com/${REPO}/issues/new`;
export const SECURITY_URL = `https://github.com/${REPO}/security/advisories/new`;

const FEEDBACK_ENDPOINT = "https://vyu.bycrz.dev/api/feedback";

export interface FeedbackPayload {
  schemaVersion: 1;
  ratings: {
    performance: number;
    reliability: number;
    uiClarity: number;
    overall: number;
  };
  features: Record<string, string>;
  painPoint: string;
  improvement: string;
  frequency: string;
  retention: string;
}

export async function submitFeedback(payload: FeedbackPayload): Promise<void> {
  const response = await fetch(FEEDBACK_ENDPOINT, {
    method: "POST",
    credentials: "omit",
    referrerPolicy: "no-referrer",
    redirect: "error",
    signal: AbortSignal.timeout(12000),
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });

  if (response.status !== 204) {
    throw new Error(`HTTP ${response.status}`);
  }
}
