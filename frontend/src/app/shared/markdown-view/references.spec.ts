import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { Router } from '@angular/router';
import { MarkdownView } from './markdown-view';
import { REFERENCES_REPOSITORY } from './references';

describe('references in a Markdown text', () => {
  const navigateByUrl = vi.fn();

  function render(content: string, path: string[] | null = ['team', 'web app']): HTMLElement {
    TestBed.configureTestingModule({
      providers: [
        { provide: REFERENCES_REPOSITORY, useValue: signal(path) },
        { provide: Router, useValue: { navigateByUrl } },
      ],
    });
    const fixture = TestBed.createComponent(MarkdownView);
    fixture.componentRef.setInput('content', content);
    fixture.detectChanges();
    return fixture.nativeElement as HTMLElement;
  }

  const links = (el: HTMLElement) => Array.from(el.querySelectorAll('a'), (a) => `${a.textContent} ${a.getAttribute('href')}`);
  const names = (el: HTMLElement) => Array.from(el.querySelectorAll('strong'), (name) => name.textContent);

  it('links the issues and sets the names off', () => {
    const el = render('Closes #12, see (#3) and @Ana.\n\n- @bob_2: #4');
    expect(links(el)).toEqual(['#12 /repositories/team/web%20app/-/issues/12', '#3 /repositories/team/web%20app/-/issues/3', '#4 /repositories/team/web%20app/-/issues/4']);
    expect(names(el)).toEqual(['@Ana', '@bob_2']);
    expect(el.textContent).toContain('Closes #12, see (#3) and @Ana.');
  });

  it('leaves code, links, addresses, packages and colours alone', () => {
    const el = render('`#1 @ana` [#2 @bob](https://example.com) a@b.c @scope/pkg page#3 #4a #0 &#35;\n\n```\n#5 @eve\n```');
    expect(links(el)).toEqual(['#2 @bob https://example.com', 'a@b.c mailto:a@b.c']);
    expect(names(el)).toEqual([]);
  });

  it('keeps what an author writes around a reference as text', () => {
    const el = render('&lt;img src=x onerror=alert(1)&gt; #1 &lt;b&gt;');
    expect(el.querySelector('img, b')).toBeNull();
    expect(el.textContent).toContain('<img src=x onerror=alert(1)> #1 <b>');
  });

  it('opens an issue without reloading the page', () => {
    render('#12').querySelector('a')!.click();
    expect(navigateByUrl).toHaveBeenCalledWith('/repositories/team/web%20app/-/issues/12');
  });

  it('does nothing until the repository is known', () => {
    const el = render('#12 @ana', null);
    expect(el.querySelector('a, strong')).toBeNull();
  });
});
