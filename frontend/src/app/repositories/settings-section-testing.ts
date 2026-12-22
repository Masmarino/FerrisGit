// Spec-only setup shared by the settings sections.
import { EnvironmentProviders, Provider, Type } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { GbtToastService } from '@masmarino/gabarit/toaster';

export function createSettingsSection<T>(component: Type<T>, providers: (Provider | EnvironmentProviders)[]) {
  const toastStub = { show: vi.fn() };
  TestBed.configureTestingModule({ providers: [...providers, { provide: GbtToastService, useValue: toastStub }] });
  const fixture = TestBed.createComponent(component);
  fixture.componentRef.setInput('repositoryId', 'repo-1');
  return { fixture, component: fixture.componentInstance, toastStub };
}
