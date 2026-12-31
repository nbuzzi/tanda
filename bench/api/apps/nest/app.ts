// The API as NestJS shows it: a module, a controller, a service, classes with decorators of class-validator and ValidationPipe.
import { Body, Controller, DefaultValuePipe, Get, Injectable, Module, NotFoundException, Param, ParseIntPipe, Post, Query, ValidationPipe } from "@nestjs/common";
import { Type } from "class-transformer";
import { ArrayMaxSize, ArrayMinSize, IsArray, IsInt, IsOptional, IsString, Matches, Max, MaxLength, Min, ValidateNested } from "class-validator";
import { readFileSync } from "node:fs";

interface User { id: number; name: string; email: string; active: boolean; tags: string[] }
interface Product { id: number; name: string; price_cents: number; stock: number }

class Line {
  @IsInt() @Min(1) @Max(100) product!: number;
  @IsInt() @Min(1) @Max(100) quantity!: number;
}

class NewOrder {
  // The same pattern as in the other programs: @IsEmail() checks much more, and takes longer.
  @Matches(/^[^@\s]+@[^@\s]+\.[^@\s]+$/) customer!: string;
  @IsArray() @ArrayMinSize(1) @ArrayMaxSize(20) @ValidateNested({ each: true }) @Type(() => Line) items!: Line[];
  @IsOptional() @IsString() @MaxLength(200) note?: string;
}

@Injectable()
class Catalog {
  private readonly known: { users: User[]; products: Product[] } = JSON.parse(readFileSync("data.json", "utf8"));

  user(id: number): User {
    const found = this.known.users[id - 1];
    if (!found) throw new NotFoundException();
    return found;
  }

  products(limit: number): Product[] {
    return this.known.products.slice(0, limit);
  }

  order(order: NewOrder) {
    const total = order.items.reduce((sum, line) => sum + this.known.products[line.product - 1].price_cents * line.quantity, 0);
    return { customer: order.customer, lines: order.items.length, total_cents: total };
  }
}

@Controller()
class Api {
  constructor(private readonly catalog: Catalog) {}

  @Get("users/:id")
  user(@Param("id", ParseIntPipe) id: number) {
    return this.catalog.user(id);
  }

  @Get("products")
  products(@Query("limit", new DefaultValuePipe(20), ParseIntPipe) limit: number) {
    return this.catalog.products(limit);
  }

  @Post("orders")
  add(@Body(new ValidationPipe({ errorHttpStatusCode: 422 })) order: NewOrder) {
    return this.catalog.order(order);
  }
}

@Module({ controllers: [Api], providers: [Catalog] })
export class AppModule {}
