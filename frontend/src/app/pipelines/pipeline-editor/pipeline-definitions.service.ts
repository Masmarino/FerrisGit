import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

export interface JobDto {
  stage: string;
  image: string;
  script: string[];
  variables: Record<string, string>;
  needs: string[];
  tags: string[];
  cache: string[];
  /** What the job keeps once it is over, as in the file. */
  artifacts?: ArtifactsDto;
  rules?: JobRulesDto;
  /** The workflow this job calls, by key: its jobs run in its place, with `with` as inputs and only the `secrets` named. */
  workflow?: string;
  with?: Record<string, string>;
  secrets?: string[];
}

export interface ArtifactsDto {
  paths: string[];
  /** `30 days`, `1w`, `12h`... 30 days when absent. */
  expire_in?: string;
  when?: 'on_success' | 'on_failure' | 'always';
}

/** What a workflow takes when started by hand, as its file says. */
export interface InputDefinitionDto {
  type?: 'string' | 'boolean' | 'choice';
  description?: string;
  required?: boolean;
  default?: string | number | boolean;
  options?: string[];
}

/** When a job runs. A key left out is no condition. */
export interface JobRulesDto {
  branches?: string[];
  tags?: string[];
  mergeRequests?: boolean;
  /** The job runs in scheduled pipelines, whatever their branch. Only ever `true`. */
  schedules?: boolean;
  changes?: string[];
  /** The job waits for someone to start it, in the pipelines the other keys name. Only ever `true`. */
  manual?: boolean;
}

/** A pipeline as the server's parser reads it: stages in order, jobs by name. */
export interface DefinitionDto {
  /** A workflow's name, what starts it, and its inputs. The editor keeps them as they are. */
  name?: string;
  on?: string[];
  inputs?: Record<string, InputDefinitionDto>;
  stages: string[];
  jobs: Record<string, JobDto>;
}

/**
 * What the server found wrong, with a stable `code` and the names it concerns. `message` is the parser's own English
 * text.
 */
export interface PipelineProblem {
  code: string;
  message: string;
  job?: string;
  stage?: string;
  dependency?: string;
  key?: string;
  jobs?: string[];
}

/** Something the server accepts but that is probably a mistake. */
export interface PipelineWarning {
  code: string;
  job?: string;
  stage?: string;
}

export interface ParsedPipeline {
  /** `null` when the YAML itself is malformed. A file with wrong stages or dependencies still has a definition. */
  definition: DefinitionDto | null;
  problems: PipelineProblem[];
  warnings: PipelineWarning[];
  /** Fields of the file that a rewrite would drop, as dotted paths. */
  ignoredFields: string[];
  hasComments: boolean;
}

export interface RenderedPipeline {
  yaml: string;
  problems: PipelineProblem[];
  warnings: PipelineWarning[];
}

/**
 * The repository's pipeline file as it is on the default branch. A repository without any commit has neither branch nor
 * file.
 */
export interface RepositoryPipelineFile {
  /** Where the repository keeps it: a repository setting, `.ferrisgit-ci.yml` by default. */
  path: string;
  branch: string | null;
  /** The tip of the branch the file was read at: saving checks that the file has not changed since. */
  baseSha: string | null;
  yaml: string | null;
}

export interface PipelineProposalRequest {
  yaml: string;
  baseSha: string;
  title: string;
  description: string;
}

/** The new branch, and the merge request that holds the change. */
export interface PipelineProposal {
  branch: string;
  commitSha: string;
  mergeRequestId: string;
}

export type PackageManager = 'npm' | 'pnpm' | 'yarnClassic' | 'yarn' | 'bun';
export type NodeFramework = 'angular' | 'react' | 'vue' | 'svelte' | 'next';
export type TestRunner = 'vitest' | 'jest' | 'karma' | 'playwright';
export type PythonTool = 'pip' | 'poetry' | 'uv';

interface ProjectBase {
  /** The project's folder, `''` for the root. */
  dir: string;
  /** The files it was recognised by. */
  evidence: string[];
}

export type DetectedProject =
  | (ProjectBase & { kind: 'rust'; workspace: boolean; toolchain: string | null; sqlxOffline: boolean; sqlxPostgres: boolean })
  | (ProjectBase & { kind: 'node'; packageManager: PackageManager; nodeVersion: string | null; scripts: Record<string, string>; framework: NodeFramework | null; testRunner: TestRunner | null })
  | (ProjectBase & { kind: 'go'; goVersion: string | null })
  | (ProjectBase & { kind: 'python'; tool: PythonTool; pythonVersion: string | null; pytest: boolean; ruff: boolean });

/**
 * What the default branch is made of, as the server read it. The editor's proposals start from here. These types mirror
 * repository_profile.rs, and repository-profile.contract.spec.ts checks them against a sample that the server's own
 * tests keep up to date.
 */
export interface RepositoryProfile {
  projects: DetectedProject[];
  /** Folders with a Dockerfile, `''` for the root. */
  dockerfiles: string[];
  /** Folders with a Helm chart. */
  helmCharts: string[];
}

/**
 * The pipeline editor's calls. Parsing and writing are done by the server's own parser, so the editor can never
 * disagree with it.
 */
@Injectable({ providedIn: 'root' })
export class PipelineDefinitionsService {
  private http = inject(HttpClient);

  repositoryFile(repositoryId: string): Observable<RepositoryPipelineFile> {
    return this.http.get<RepositoryPipelineFile>(`/api/repositories/${repositoryId}/pipeline-definition`);
  }

  /** What the repository is made of, to propose a pipeline that fits it. */
  repositoryProfile(repositoryId: string): Observable<RepositoryProfile> {
    return this.http.get<RepositoryProfile>(`/api/repositories/${repositoryId}/pipeline-definition/profile`);
  }

  /** Saves on a new branch and opens a merge request: the default branch is never written to. */
  propose(repositoryId: string, request: PipelineProposalRequest): Observable<PipelineProposal> {
    return this.http.post<PipelineProposal>(`/api/repositories/${repositoryId}/pipeline-definition/proposal`, request);
  }

  parse(yaml: string): Observable<ParsedPipeline> {
    return this.http.post<ParsedPipeline>('/api/pipeline-definitions/parse', { yaml });
  }

  render(definition: DefinitionDto): Observable<RenderedPipeline> {
    return this.http.post<RenderedPipeline>('/api/pipeline-definitions/render', { definition });
  }
}
