import { LinkDrawing } from './link-drawing';

describe('LinkDrawing', () => {
  const connect = vi.fn();
  let drawing: LinkDrawing;
  let under: Element | null;

  beforeEach(() => {
    connect.mockClear();
    document.body.innerHTML = '<div data-board><div data-job="a"><i></i></div><div data-job="b"></div><div data-job="c"></div></div>';
    document.elementFromPoint = () => under;
    under = null;
    drawing = new LinkDrawing(() => ['b'], connect);
    document.querySelector('i')!.addEventListener('pointerdown', (event) => drawing.start(event as PointerEvent, 'a'));
    document.querySelector('i')!.dispatchEvent(new MouseEvent('pointerdown', { button: 0 }));
  });

  afterEach(() => (document.body.innerHTML = ''));

  const over = (name: string, type: string) => {
    under = document.querySelector(`[data-job="${name}"]`);
    document.dispatchEvent(new MouseEvent(type));
  };

  it('links the job it is let go on', () => {
    over('b', 'pointermove');
    expect(drawing.draft()).toMatchObject({ from: 'a', to: 'b' });

    over('b', 'pointerup');
    expect(connect).toHaveBeenCalledExactlyOnceWith('a', 'b');
    expect(drawing.draft()).toBeNull();
  });

  it('links nothing on a job that cannot wait for it', () => {
    over('c', 'pointerup');

    expect(connect).not.toHaveBeenCalled();
    expect(drawing.draft()).toBeNull();
  });

  it('gives up with Escape', () => {
    over('b', 'pointermove');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    over('b', 'pointerup');

    expect(connect).not.toHaveBeenCalled();
  });
});
