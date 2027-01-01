import { useState } from 'react';
import { EmptyState } from './empty-state';
import { FormField, Select } from './form-field';
import { useProjects } from '../../lib/api/hooks';
import type { Project } from '../../lib/api/types';

// The merchant (project) picker (Gate 6 extraction for story N4):
// the Conversions screen and the Wallet registry screen both pick
// one active merchant before they read that merchant's data — the
// retired projectSelect() filtered disabled merchants out, and the
// controlled select keeps the first active merchant as the
// effective value until the operator chooses. That read, filter
// and select live once here; each screen supplies its own wording
// from the central text module and renders its own states around
// the picker.
export function useProjectSelection(enabled = true) {
  const projectsQ = useProjects(enabled);
  const [projectId, setProjectId] = useState('');
  const projects = (projectsQ.data?.projects ?? []).filter((p) => !p.disabledAt);
  const selectedProject = projectId || projects[0]?.id || '';
  return { projectsQ, projects, selectedProject, setProjectId };
}

export interface ProjectPickerProps {
  label: string;
  noProjectOption: string;
  projects: readonly Project[];
  value: string;
  onChange: (projectId: string) => void;
  noProjectMessage?: string;
}

export function ProjectPicker({ label, noProjectOption, projects, value, onChange, noProjectMessage }: ProjectPickerProps) {
  return (
    <>
      <FormField label={label}>
        <Select name="projectId" required value={value} onChange={(e) => onChange(e.target.value)}>
          {projects.length === 0 ? (
            <option value="">{noProjectOption}</option>
          ) : (
            projects.map((project) => (
              <option key={project.id} value={project.id}>
                {project.name}
              </option>
            ))
          )}
        </Select>
      </FormField>
      {projects.length === 0 && noProjectMessage ? <EmptyState message={noProjectMessage} /> : null}
    </>
  );
}
