import { HttpInterceptorFn } from '@angular/common/http';
import { activeLanguage } from './translator';

/**
 * Tells the server which language the interface is in, rather than the browser's: the e-mails it sends because of a
 * request, such as a registration or an invitation, are written in it.
 */
export const languageInterceptor: HttpInterceptorFn = (req, next) => next(req.clone({ setHeaders: { 'Accept-Language': activeLanguage() } }));
