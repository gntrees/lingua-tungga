export type TargetEvidence = {
  suite?: string;
  cases?: number;
  passed?: number;
  conformance?: number;
  conformance_passed?: number;
};

export type CorpusCase = {
  id: string;
  title: string;
  why: string;
  feature: string;
  spec: string;
  kind: string;
  entry: string;
  files: Record<string, string>;
  stdout: Record<string, string[]>;
  diagnostic: string | null;
  status: Record<string, string>;
};

export type CorpusFeature = {
  id: string;
  title: string;
  spec: string;
  cases: string[];
};

export type Corpus = {
  schema: number;
  generated_at: string;
  git: { commit?: string; dirty?: boolean } | null;
  stale: boolean;
  targets: Record<string, TargetEvidence> | null;
  case_targets: string[];
  features: CorpusFeature[];
  cases: CorpusCase[];
};

const CORPUS_URL = "/assets/playground/corpus.json";

function isCorpus(value: unknown): value is Corpus {
  if (typeof value !== "object" || value === null) return false;
  if (!("cases" in value) || !Array.isArray(value.cases)) return false;
  if (!("features" in value) || !Array.isArray(value.features)) return false;
  return true;
}

export async function loadCorpus(): Promise<Corpus> {
  const response = await fetch(CORPUS_URL);
  if (!response.ok) {
    throw new Error(`corpus: HTTP ${response.status}`);
  }
  const value: unknown = await response.json();
  if (!isCorpus(value)) {
    throw new Error("corpus: unexpected shape");
  }
  return value;
}
