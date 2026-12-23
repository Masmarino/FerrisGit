import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { AdminAuditService, AuditFilter } from './admin-audit.service';

const NO_FILTER: AuditFilter = { q: '', types: [], from: null, to: null };

describe('AdminAuditService', () => {
  let service: AdminAuditService;
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({ providers: [provideHttpClient(), provideHttpClientTesting()] });
    service = TestBed.inject(AdminAuditService);
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => http.verify());

  it('asks for a page without the filters left empty', () => {
    service.list(NO_FILTER, 3).subscribe();

    const { params } = http.expectOne((r) => r.url === '/api/admin/audit-log').request;
    expect(params.keys().sort()).toEqual(['page', 'perPage']);
    expect(params.get('page')).toBe('3');
  });

  it('sends whole local days: from the first midnight to the one after the last day', () => {
    // The clocks change on 25 October 2026 in Europe: that day lasts 25 hours there.
    service.export({ q: 'alice', types: ['LoginFailed', 'MfaDisabled'], from: new Date(2026, 9, 25), to: new Date(2026, 9, 25) }).subscribe();

    const request = http.expectOne((r) => r.url === '/api/admin/audit-log/export').request;
    expect(request.responseType).toBe('blob');
    expect(request.params.get('q')).toBe('alice');
    expect(request.params.get('type')).toBe('LoginFailed,MfaDisabled');
    expect(request.params.get('from')).toBe(new Date(2026, 9, 25).toISOString());
    expect(request.params.get('to')).toBe(new Date(2026, 9, 26).toISOString());
  });
});
