import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRoute, convertToParamMap, provideRouter } from '@angular/router';
import { BUILT_IN_TYPES } from '../../issues/issue-type-fixtures';
import { GroupsService } from '../groups.service';
import { GroupIssueTypes } from './group-issue-types';
import { of } from 'rxjs';

describe('GroupIssueTypes', () => {
  it("shows the group's types, and goes back to the group", () => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(),
        provideHttpClientTesting(),
        provideRouter([]),
        { provide: ActivatedRoute, useValue: { snapshot: { paramMap: convertToParamMap({ id: 'g1' }) } } },
        { provide: GroupsService, useValue: { listMember: () => of([{ id: 'g1', path: 'atelier/meteo' }]) } },
      ],
    });
    const fixture = TestBed.createComponent(GroupIssueTypes);
    fixture.detectChanges();
    TestBed.inject(HttpTestingController).expectOne('/api/groups/g1/issue-types').flush(BUILT_IN_TYPES);
    fixture.detectChanges();
    const el = fixture.nativeElement as HTMLElement;

    expect(el.querySelector('gbt-page-header a')!.getAttribute('href')).toBe('/repositories/atelier/meteo');
    expect(el.querySelectorAll('.issue-types__row')).toHaveLength(5);
  });
});
