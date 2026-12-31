import { TestBed } from '@angular/core/testing'
import { Router } from '@angular/router'
import { BLANK_ROUTES, setUpTestApp } from '../../testing/transloco-testing'
import { Roadmap } from './roadmap'

describe('Roadmap', () => {
  beforeEach(async () => {
    await setUpTestApp({ imports: [Roadmap], lang: 'en', routes: BLANK_ROUTES })
    await TestBed.inject(Router).navigateByUrl('/en/roadmap')
  })

  it('ticks what has shipped and leaves the rest to do', async () => {
    const fixture = TestBed.createComponent(Roadmap)
    await fixture.whenStable()
    const root: HTMLElement = fixture.nativeElement

    const statuses = Array.from(root.querySelectorAll('.status')).map((s) => s.textContent?.trim())
    expect(statuses).toEqual([
      'Shipped',
      'Planned',
      'Planned',
      'Planned',
      'Planned',
      'Planned',
      'Under consideration',
    ])
    const lists = Array.from(root.querySelectorAll('ul.list--ruled'))
    expect(lists.map((list) => list.classList.contains('check-list'))).toEqual([
      true,
      false,
      false,
      false,
      false,
      false,
      false,
    ])
    expect(lists[0].querySelectorAll('li')).toHaveLength(10)
  })

  it('shows every item of the translations, and no missing key', async () => {
    const fixture = TestBed.createComponent(Roadmap)
    await fixture.whenStable()

    expect((fixture.nativeElement as HTMLElement).textContent).not.toMatch(/roadmap\.groups\./)
  })
})
