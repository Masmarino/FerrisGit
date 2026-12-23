import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { of, throwError } from 'rxjs';
import { SettingsService } from '../../settings/settings.service';
import { GroupsService } from '../groups.service';
import { GroupRunners } from './group-runners';

describe('GroupRunners', () => {
  function setup(memberships: unknown) {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: ActivatedRoute, useValue: { snapshot: { paramMap: convertToParamMap({ id: 'g2' }) } } },
        { provide: GroupsService, useValue: { listMember: () => memberships } },
        { provide: SettingsService, useValue: { publicSettings: signal({ executionEngine: 'docker-runners', dockerInJobs: false }) } },
      ],
    });
    const fixture = TestBed.createComponent(GroupRunners);
    fixture.detectChanges();
    TestBed.inject(HttpTestingController).expectOne('/api/groups/g2/runners').flush({ registrationTokenConfigured: false, runners: [] });
    fixture.detectChanges();
    return fixture.nativeElement as HTMLElement;
  }

  it("lists the group's runners under its path, and links back to it", () => {
    const el = setup(of([{ id: 'g1', path: 'acme' }, { id: 'g2', path: 'acme/backend' }]));
    expect(el.querySelector('.group-runners__path')?.textContent).toBe('acme/backend');
    expect(el.querySelector('a[gbtButton]')?.getAttribute('href')).toBe('/repositories/acme/backend');
    expect(el.querySelector('fg-scoped-runners gbt-empty-state')).not.toBeNull();
  });

  it('works without the path when it cannot be read', () => {
    const el = setup(throwError(() => new Error('down')));
    expect(el.querySelector('.group-runners__path')).toBeNull();
    expect(el.querySelector('a[gbtButton]')?.getAttribute('href')).toBe('/repositories');
    expect(el.querySelector('fg-scoped-runners gbt-empty-state')).not.toBeNull();
  });
});
